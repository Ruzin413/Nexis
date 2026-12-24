//! Multi-line prompt box. Enter sends, Shift+Enter starts a new line.
//! [`Prompt::masked`] makes a one-line box for a secret, shown as dots;
//! [`Prompt::search`] a one-line box whose text the owner reads as it
//! changes.

use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point,
    prelude::*, px, relative, rgba, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{self, rgb};

actions!(
    prompt,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectAll,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        SelectHome,
        SelectEnd,
        Undo,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        NewLine,
        Indent,
        Outdent,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let c = Some("Prompt");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("ctrl-a", SelectAll, c),
        KeyBinding::new("ctrl-left", WordLeft, c),
        KeyBinding::new("ctrl-right", WordRight, c),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, c),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, c),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, c),
        KeyBinding::new("ctrl-delete", DeleteWordRight, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-v", Paste, c),
        KeyBinding::new("ctrl-c", Copy, c),
        KeyBinding::new("ctrl-x", Cut, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("shift-enter", NewLine, c),
    ]);
}

/// The text the user sent.
pub struct Submitted(pub String);

/// Keys that a box of one line leaves to its owner: the arrows of a number, a
/// list below it, the button Enter presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Up,
    Down,
    Enter,
}

/// Shown in place of each character of a masked box.
const DOT: char = '\u{2022}';

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Prompt,
    Masked,
    Search,
}

pub struct Prompt {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    lines: Vec<WrappedLine>,
    bounds: Option<Bounds<Pixels>>,
    line_height: Pixels,
    dragging: bool,
    kind: Kind,
    /// Enter begins a new line and sends nothing.
    enter_breaks: bool,
    /// Lines have levels, stated by [`LEVEL`] before their text.
    levels: bool,
    /// How high the box gets at most, if not as high as usual.
    most: Option<f32>,
    /// Earlier texts with their selections, for Ctrl+Z.
    earlier: Vec<(String, Range<usize>)>,
    /// Letters typed one after the other are one step of `earlier`.
    typing: bool,
    /// Parts with a waved line under them in a color, in order.
    waves: Vec<(Range<usize>, u32)>,
    scroll: ScrollHandle,
    /// The caret moved: scroll to it.
    follow: bool,
}

/// What stands under each part of a text of `len` bytes: a line under what is
/// being composed, waves under what is wrong. The parts are all of the text.
fn under(
    len: usize,
    marked: Range<usize>,
    waves: &[(Range<usize>, u32)],
) -> Vec<(usize, Option<UnderlineStyle>)> {
    let mut out = Vec::new();
    let mut at = 0;
    let line = UnderlineStyle {
        thickness: px(1.),
        ..Default::default()
    };
    let wave = |color: u32| UnderlineStyle {
        thickness: px(1.),
        color: Some(rgb(color).into()),
        wavy: true,
    };
    let apart = |r: &Range<usize>| r.end <= marked.start || marked.end <= r.start;
    let waves = waves.iter().filter(|w| marked.is_empty() || apart(&w.0));
    let mut parts: Vec<_> = waves.map(|(r, c)| (r.clone(), wave(*c))).collect();
    parts.push((marked.clone(), line));
    parts.sort_by_key(|p| p.0.start);
    for (r, style) in parts {
        if r.is_empty() || r.start < at || r.end > len {
            continue;
        }
        out.push((r.start - at, None));
        out.push((r.len(), Some(style)));
        at = r.end;
    }
    out.push((len - at, None));
    out.retain(|p| p.0 > 0 || len == 0);
    out
}

/// Stands before a line of a list once for each level it is below the first.
pub const LEVEL: &str = "    ";

/// How many steps Ctrl+Z goes back.
const STEPS: usize = 100;

impl EventEmitter<Submitted> for Prompt {}
impl EventEmitter<Pressed> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Prompt {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            lines: Vec::new(),
            bounds: None,
            line_height: px(20.),
            dragging: false,
            kind: Kind::Prompt,
            enter_breaks: false,
            levels: false,
            most: None,
            earlier: Vec::new(),
            typing: false,
            waves: Vec::new(),
            scroll: ScrollHandle::new(),
            follow: false,
        }
    }

    /// One line whose text is shown as dots and cannot be copied. Enter
    /// sends it and empties the box.
    pub fn masked(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            kind: Kind::Masked,
            ..Self::new(placeholder, cx)
        }
    }

    /// One line, kept when Enter is pressed. Observe it to read the text.
    pub fn search(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            kind: Kind::Search,
            ..Self::new(placeholder, cx)
        }
    }

    /// A box for a longer text: Enter begins a new line.
    pub fn keeps_enter(mut self) -> Self {
        self.enter_breaks = true;
        self
    }

    /// A list whose lines have levels: Tab and Shift+Tab change them when the
    /// owner binds them to [`Indent`] and [`Outdent`].
    pub fn keeps_levels(mut self) -> Self {
        self.enter_breaks = true;
        self.levels = true;
        self
    }

    /// How high the box gets before it scrolls; `None` for the usual height.
    pub fn set_most(&mut self, height: Option<f32>, cx: &mut Context<Self>) {
        if self.most != height {
            self.most = height;
            cx.notify();
        }
    }

    /// Draws waved lines under parts of the text: what is wrong, in order and
    /// each in its color. They count for the text as it is now; the owner sets
    /// them again when it changed.
    pub fn set_waves(&mut self, waves: Vec<(Range<usize>, u32)>, cx: &mut Context<Self>) {
        if self.waves != waves {
            self.waves = waves;
            cx.notify();
        }
    }

    /// The caret, while letters are typed one after the other.
    pub fn typing_at(&self) -> Option<usize> {
        (self.typing || self.marked.is_some()).then(|| self.cursor())
    }

    pub fn selection(&self) -> Range<usize> {
        self.selected.clone()
    }

    /// Selects a part of the text and scrolls to it.
    pub fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if self.text.get(range.clone()).is_some() {
            self.move_to(range.end, cx);
            self.selected = range;
        }
    }

    /// The place in the text under a point of the window.
    pub fn place_under(&self, at: Point<Pixels>) -> usize {
        self.index_at(at)
    }

    /// Moves the lines of the selection a level in or out.
    fn indent(&mut self, deeper: bool, cx: &mut Context<Self>) {
        let start = self.text[..self.selected.start]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        let end = self.selected.end;
        let end = end + self.text[end..].find('\n').unwrap_or(self.text.len() - end);
        let line = |l: &str| match deeper {
            true => LEVEL.to_owned() + l,
            false => l.strip_prefix(LEVEL).unwrap_or(l.trim_start()).to_owned(),
        };
        let old = &self.text[start..end];
        let new = old.split('\n').map(line).collect::<Vec<_>>().join("\n");
        if new == old {
            return;
        }
        let several = old.contains('\n');
        // The caret stays as far from the end of its line as it is.
        let left = end - self.cursor();
        self.replace(start..end, &new, cx);
        let end = start + new.len();
        self.selected = match several {
            true => start..end,
            false => {
                let at = end.saturating_sub(left).max(start);
                at..at
            }
        };
        cx.notify();
    }

    /// A new line at the level of this one.
    fn new_line(&mut self, cx: &mut Context<Self>) {
        let mut text = "\n".to_owned();
        if self.levels {
            let start = self.text[..self.selected.start]
                .rfind('\n')
                .map_or(0, |i| i + 1);
            let mut line = &self.text[start..self.selected.start];
            while let Some(rest) = line.strip_prefix(LEVEL) {
                text.push_str(LEVEL);
                line = rest;
            }
        }
        self.replace(self.selected.clone(), &text, cx);
    }

    /// Whether only the spaces of a level stand before the caret in its line.
    fn before_level(&self) -> bool {
        let before = &self.text[..self.selected.start];
        let line = before.rfind('\n').map_or(before, |i| &before[i + 1..]);
        self.levels && self.selected.is_empty() && line.trim_start().is_empty() && !line.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The text being typed. Not available for a masked box.
    pub fn text(&self) -> &str {
        if self.kind == Kind::Masked {
            ""
        } else {
            &self.text
        }
    }

    /// The text as painted: dots in a masked box.
    fn shown(&self) -> String {
        match self.kind {
            Kind::Masked => self.text.chars().map(|_| DOT).collect(),
            _ => self.text.clone(),
        }
    }

    /// Byte offset in the painted text for offset `at` in the text.
    fn shown_index(&self, at: usize) -> usize {
        match self.kind {
            Kind::Masked => self.text[..at].chars().count() * DOT.len_utf8(),
            _ => at,
        }
    }

    /// Offset in the text for byte offset `at` in the painted text.
    fn text_index(&self, at: usize) -> usize {
        match self.kind {
            Kind::Masked => self
                .text
                .char_indices()
                .nth(at / DOT.len_utf8())
                .map_or(self.text.len(), |(i, _)| i),
            _ => at,
        }
    }

    /// What stands there while it is empty.
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = text.into();
        cx.notify();
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_owned();
        self.marked = None;
        self.earlier.clear();
        self.move_to(self.text.len(), cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some((text, selected)) = self.earlier.pop() {
            self.text = text;
            self.selected = selected;
            self.reversed = false;
            self.marked = None;
            self.typing = false;
            self.follow = true;
            cx.notify();
        }
    }

    /// The beginning of the word before `at`, or the end of the one after.
    fn word_edge(&self, at: usize, forward: bool) -> usize {
        // The words of a password are not to be found out.
        if self.kind == Kind::Masked {
            return if forward { self.text.len() } else { 0 };
        }
        let is_word = |w: &str| w.chars().any(char::is_alphanumeric);
        if forward {
            self.text[at..]
                .split_word_bound_indices()
                .find(|(_, w)| is_word(w))
                .map_or(self.text.len(), |(i, w)| at + i + w.len())
        } else {
            self.text[..at]
                .split_word_bound_indices()
                .rev()
                .find(|(_, w)| is_word(w))
                .map_or(0, |(i, _)| i)
        }
    }

    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if self.is_empty() || self.kind == Kind::Search {
            return;
        }
        let text = std::mem::take(&mut self.text);
        self.earlier.clear();
        self.marked = None;
        self.move_to(0, cx);
        cx.emit(Submitted(text.trim().to_owned()));
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    fn move_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.typing = false;
        self.selected = at..at;
        self.reversed = false;
        self.follow = true;
        cx.notify();
    }

    fn select_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.follow = true;
        if self.reversed {
            self.selected.start = at;
        } else {
            self.selected.end = at;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn before(&self, at: usize) -> usize {
        self.text[..at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn after(&self, at: usize) -> usize {
        self.text[at..]
            .graphemes(true)
            .next()
            .map_or(self.text.len(), |g| at + g.len())
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let text = if self.kind == Kind::Prompt {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.replace(['\r', '\n'], "")
        };
        // A secret is not kept in more places than it must be.
        let typed = range.is_empty() && text.chars().count() == 1 && text != " ";
        if self.kind != Kind::Masked && !(typed && self.typing) && self.marked.is_none() {
            if self.earlier.len() == STEPS {
                self.earlier.remove(0);
            }
            self.earlier
                .push((self.text.clone(), self.selected.clone()));
        }
        self.text.replace_range(range.clone(), &text);
        self.marked = None;
        self.move_to(range.start + text.len(), cx);
        self.typing = typed;
    }

    /// Position relative to the text's top left corner.
    fn position(&self, at: usize) -> Point<Pixels> {
        let at = self.shown_index(at);
        let (mut start, mut y) = (0, px(0.));
        for line in &self.lines {
            if at <= start + line.len() {
                let p = line
                    .position_for_index(at - start, self.line_height)
                    .unwrap_or_default();
                return point(p.x, p.y + y);
            }
            start += line.len() + 1;
            y += line.size(self.line_height).height;
        }
        point(px(0.), px(0.))
    }

    fn index_at(&self, at: Point<Pixels>) -> usize {
        let Some(bounds) = self.bounds.filter(|_| !self.text.is_empty()) else {
            return 0;
        };
        let local = at - bounds.origin;
        if local.y < px(0.) {
            return 0;
        }
        let (mut start, mut y) = (0, px(0.));
        for line in &self.lines {
            let height = line.size(self.line_height).height;
            if local.y < y + height {
                let p = point(local.x.max(px(0.)), local.y - y);
                let (Ok(i) | Err(i)) = line.closest_index_for_position(p, self.line_height);
                return self.text_index(start + i);
            }
            start += line.len() + 1;
            y += height;
        }
        self.text.len()
    }

    fn vertical(&mut self, lines: f32, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds else { return };
        let p = self.position(self.cursor());
        let at = self.index_at(point(
            bounds.left() + p.x,
            bounds.top() + p.y + self.line_height * (lines + 0.5),
        ));
        self.move_to(at, cx);
    }

    fn line_edge(&self, end: bool) -> usize {
        let at = self.cursor();
        if end {
            self.text[at..]
                .find('\n')
                .map_or(self.text.len(), |i| at + i)
        } else {
            self.text[..at].rfind('\n').map_or(0, |i| i + 1)
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() && self.kind != Kind::Masked {
            let text = self.text[self.selected.clone()].to_owned();
            crate::clipboard::write(cx, ClipboardItem::new_string(text));
        }
    }

    fn utf8_at(&self, offset: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.text.char_indices() {
            if units >= offset {
                return i;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    fn utf16_at(&self, at: usize) -> usize {
        self.text[..at].encode_utf16().count()
    }

    fn range_from(&self, r: &Range<usize>) -> Range<usize> {
        let start = self.utf8_at(r.start);
        start..self.utf8_at(r.end).max(start)
    }

    fn range_to(&self, r: &Range<usize>) -> Range<usize> {
        self.utf16_at(r.start)..self.utf16_at(r.end)
    }

    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| self.range_from(&r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone())
    }
}

impl EntityInputHandler for Prompt {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from(&range);
        *actual = Some(self.range_to(&range));
        let text = &self.text[range];
        Some(match self.kind {
            Kind::Masked => text.encode_utf16().map(|_| DOT).collect(),
            _ => text.to_owned(),
        })
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.range_from(&range);
        self.reversed = false;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.utf16_at(self.text.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.target(range), text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range);
        self.text.replace_range(range.clone(), text);
        let end = range.start + text.len();
        self.marked = (!text.is_empty()).then_some(range.start..end);
        let base = self.utf16_at(range.start);
        self.selected = selected
            .map(|s| self.range_from(&(base + s.start..base + s.end)))
            .map_or(end..end, |s| s.start.min(end)..s.end.min(end));
        self.reversed = false;
        self.follow = true;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let p = self.position(self.range_from(&range).start);
        Some(Bounds::new(
            bounds.origin + p,
            size(px(1.), self.line_height),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.utf16_at(self.index_at(at)))
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("prompt")
            .key_context("Prompt")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .when(self.kind == Kind::Prompt, |d| {
                let most = if self.levels { 420. } else { 180. };
                {
                    let most = self.most.unwrap_or(most);
                    d.min_h(px(most.min(44.))).max_h(px(most))
                }
            })
            .when(self.kind != Kind::Prompt, |d| {
                d.min_h(px(20.)).max_h(px(64.))
            })
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .line_height(px(20.))
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                if this.before_level() {
                    return this.indent(false, cx);
                }
                if this.selected.is_empty() {
                    this.selected.start = this.before(this.selected.start);
                }
                this.replace(this.selected.clone(), "", cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                if this.selected.is_empty() {
                    this.selected.end = this.after(this.selected.end);
                }
                this.replace(this.selected.clone(), "", cx);
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| {
                let s = &this.selected;
                let at = if s.is_empty() {
                    this.before(s.start)
                } else {
                    s.start
                };
                this.move_to(at, cx);
            }))
            .on_action(cx.listener(|this, _: &Right, _, cx| {
                let s = &this.selected;
                let at = if s.is_empty() {
                    this.after(s.end)
                } else {
                    s.end
                };
                this.move_to(at, cx);
            }))
            .on_action(cx.listener(|this, _: &Up, _, cx| match this.kind {
                Kind::Prompt => this.vertical(-1., cx),
                _ => cx.emit(Pressed::Up),
            }))
            .on_action(cx.listener(|this, _: &Down, _, cx| match this.kind {
                Kind::Prompt => this.vertical(1., cx),
                _ => cx.emit(Pressed::Down),
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| {
                this.select_to(this.before(this.cursor()), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| {
                this.select_to(this.after(this.cursor()), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| {
                this.move_to(this.word_edge(this.cursor(), false), cx)
            }))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| {
                this.move_to(this.word_edge(this.cursor(), true), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectWordLeft, _, cx| {
                this.select_to(this.word_edge(this.cursor(), false), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectWordRight, _, cx| {
                this.select_to(this.word_edge(this.cursor(), true), cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteWordLeft, _, cx| {
                if this.selected.is_empty() {
                    this.selected.start = this.word_edge(this.selected.start, false);
                }
                this.replace(this.selected.clone(), "", cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteWordRight, _, cx| {
                if this.selected.is_empty() {
                    this.selected.end = this.word_edge(this.selected.end, true);
                }
                this.replace(this.selected.clone(), "", cx);
            }))
            .on_action(
                cx.listener(|this, _: &SelectHome, _, cx| {
                    this.select_to(this.line_edge(false), cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectEnd, _, cx| this.select_to(this.line_edge(true), cx)),
            )
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.move_to(this.line_edge(false), cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.move_to(this.line_edge(true), cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                if this.kind != Kind::Masked {
                    this.copy(cx);
                    this.replace(this.selected.clone(), "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if let Some(text) = crate::clipboard::read(cx).and_then(|i| i.text()) {
                    this.replace(this.selected.clone(), &text, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewLine, _, cx| {
                if this.kind == Kind::Prompt {
                    this.new_line(cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Indent, _, cx| {
                if this.levels {
                    this.indent(true, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Outdent, _, cx| {
                if this.levels {
                    this.indent(false, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Submit, _, cx| match this.kind {
                Kind::Search => cx.emit(Pressed::Enter),
                _ if this.enter_breaks => this.new_line(cx),
                _ => this.submit(cx),
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.dragging = true;
                    let at = this.index_at(e.position);
                    if e.click_count == 3 {
                        this.select_all(cx);
                        this.dragging = false;
                    } else if e.click_count == 2 {
                        let end = this.word_edge(at, true);
                        this.selected = this.word_edge(end, false)..end;
                        this.reversed = false;
                        this.dragging = false;
                        cx.notify();
                    } else if e.modifiers.shift {
                        this.select_to(at, cx)
                    } else {
                        this.move_to(at, cx)
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.dragging {
                    this.select_to(this.index_at(e.position), cx);
                }
            }))
            .child(PromptText(cx.entity()))
    }
}

struct PromptText(Entity<Prompt>);

impl PromptText {
    fn shape(prompt: &Prompt, width: Option<Pixels>, window: &mut Window) -> Vec<WrappedLine> {
        let style = window.text_style();
        let empty = prompt.text.is_empty();
        let text: SharedString = if empty {
            prompt.placeholder.clone()
        } else {
            prompt.shown().into()
        };
        let run = |len: usize, underline: Option<UnderlineStyle>| TextRun {
            len,
            font: style.font(),
            color: if empty {
                rgb(theme::MUTED).into()
            } else {
                style.color
            },
            background_color: None,
            underline,
            strikethrough: None,
        };
        let marked = prompt.marked.clone().filter(|_| !empty).map_or(0..0, |m| {
            prompt.shown_index(m.start)..prompt.shown_index(m.end)
        });
        let letters = |r: &Range<usize>| text.get(r.clone()).is_some();
        let waves = prompt.waves.iter().filter(|w| letters(&w.0)).cloned();
        let waves: Vec<_> = match empty || prompt.kind == Kind::Masked {
            true => Vec::new(),
            false => waves.collect(),
        };
        let runs = under(text.len(), marked, &waves).into_iter();
        let runs: Vec<_> = runs.map(|(len, line)| run(len, line)).collect();
        // The hint of a box of one line is cut off, not wrapped.
        let width = width.filter(|_| !empty || prompt.kind == Kind::Prompt);
        let font_size = style.font_size.to_pixels(window.rem_size());
        window
            .text_system()
            .shape_text(text, font_size, &runs, width, None)
            .map(|lines| lines.into_vec())
            .unwrap_or_default()
    }
}

impl Element for PromptText {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let prompt = self.0.clone();
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let line_height = window.line_height();
            let lines = prompt.update(cx, |p, _| Self::shape(p, width, window));
            let height = lines
                .iter()
                .fold(px(0.), |h, l| h + l.size(line_height).height)
                .max(line_height);
            size(width.unwrap_or(px(0.)), height)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let line_height = window.line_height();
        self.0.update(cx, |p, _| {
            p.lines = Self::shape(p, Some(bounds.size.width), window);
            p.bounds = Some(bounds);
            p.line_height = line_height;
            if !std::mem::take(&mut p.follow) {
                return;
            }
            // By how much the line of the caret is out of the box.
            let (view, y) = (p.scroll.bounds(), bounds.top() + p.position(p.cursor()).y);
            let below = (y + line_height - view.bottom()).max(px(0.));
            let above = (view.top() - y).max(px(0.));
            if view.size.height >= line_height && (below > px(0.) || above > px(0.)) {
                let offset = p.scroll.offset();
                p.scroll
                    .set_offset(point(offset.x, offset.y - below + above));
                window.on_next_frame(|w, _| w.refresh());
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);

        let prompt = self.0.read(cx);
        let line_height = prompt.line_height;
        let selected = prompt.selected.clone();
        let cursor = prompt.position(prompt.cursor());
        if !selected.is_empty() {
            let (a, b) = (
                prompt.position(selected.start),
                prompt.position(selected.end),
            );
            let mut y = a.y;
            while y <= b.y {
                let left = if y == a.y { a.x } else { px(0.) };
                let right = if y == b.y { b.x } else { bounds.size.width };
                window.paint_quad(fill(
                    Bounds::from_corners(
                        bounds.origin + point(left, y),
                        bounds.origin + point(right, y + line_height),
                    ),
                    rgba(0x0078d440),
                ));
                y += line_height;
            }
        }
        let lines = self.0.update(cx, |p, _| std::mem::take(&mut p.lines));
        let mut origin = bounds.origin;
        for line in &lines {
            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
            origin.y += line.size(line_height).height;
        }
        self.0.update(cx, |p, _| p.lines = lines);
        if focus.is_focused(window) && selected.is_empty() {
            window.paint_quad(fill(
                Bounds::new(bounds.origin + cursor, size(px(1.5), line_height)),
                rgb(theme::TEXT),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(len: usize, marked: Range<usize>, waves: &[(Range<usize>, u32)]) -> Vec<(usize, i32)> {
        let kind = |u: Option<UnderlineStyle>| u.map_or(0, |u| 1 + i32::from(u.wavy));
        let all = under(len, marked, waves).into_iter();
        all.map(|(n, u)| (n, kind(u))).collect()
    }

    #[test]
    fn waves_and_the_line_of_composing_share_a_text() {
        let red = |r| (r, 0xFF0000);
        assert_eq!(parts(10, 0..0, &[]), [(10, 0)]);
        assert_eq!(parts(0, 0..0, &[]), [(0, 0)]);
        assert_eq!(parts(10, 4..6, &[]), [(4, 0), (2, 1), (4, 0)]);
        assert_eq!(
            parts(10, 0..0, &[red(0..3), red(5..10)]),
            [(3, 2), (2, 0), (5, 2)]
        );
        // What is being composed is not wrong yet.
        assert_eq!(
            parts(10, 4..6, &[red(0..3), red(5..9)]),
            [(3, 2), (1, 0), (2, 1), (4, 0)]
        );
        // Lines of a longer text than this one is now.
        assert_eq!(parts(10, 0..0, &[red(8..12)]), [(10, 0)]);
    }
}
