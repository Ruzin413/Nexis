//! The drop-downs for shapes and for icons, for all three programs: groups,
//! a search by name, and those used last.

use std::ops::Range;
use std::rc::Rc;

use ed_render::{PathCmd, Rect};
use ed_shapes::{EndKind, Group, Icon, LineEnd};
use gpui::{
    Bounds, Context, DismissEvent, Div, ElementId, Entity, EventEmitter, FillOptions, FillRule,
    FocusHandle, Focusable, Global, KeyDownEvent, MouseButton, PathBuilder, PathStyle, Pixels,
    ScrollHandle, SharedString, Stateful, Subscription, UniformListScrollHandle, Window, canvas,
    div, point, prelude::*, px, uniform_list,
};

use crate::controls::{muted, search_field};
use crate::names::Named;
use crate::prompt::{Pressed, Prompt};
use crate::theme::{self, rgb};

/// A shape to draw: its name in files, and whether a line gets an arrow at
/// its start and at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub preset: &'static str,
    pub arrows: [bool; 2],
}

impl Pick {
    const fn plain(preset: &'static str) -> Self {
        Self {
            preset,
            arrows: [false; 2],
        }
    }

    pub fn is_line(&self) -> bool {
        LINES.iter().any(|(p, _)| p.preset == self.preset)
    }

    pub fn label(&self) -> &'static str {
        let line = LINES.iter().find(|(p, _)| p == self).map(|l| l.1);
        line.or_else(|| ed_shapes::label(self.preset))
            .unwrap_or("Shape")
    }
}

const fn line(preset: &'static str, start: bool, end: bool) -> Pick {
    Pick {
        preset,
        arrows: [start, end],
    }
}

/// The lines, which the gallery of presets has without their arrows.
const LINES: [(Pick, &str); 9] = [
    (line("line", false, false), "Line"),
    (line("line", false, true), "Arrow"),
    (line("line", true, true), "Double Arrow"),
    (line("bentConnector3", false, false), "Elbow Line"),
    (line("bentConnector3", false, true), "Elbow Arrow"),
    (line("bentConnector3", true, true), "Elbow Double Arrow"),
    (line("curvedConnector3", false, false), "Curved Line"),
    (line("curvedConnector3", false, true), "Curved Arrow"),
    (line("curvedConnector3", true, true), "Curved Double Arrow"),
];

/// Shapes used last, the newest first. The app keeps them.
#[derive(Clone, Default, PartialEq)]
pub struct RecentShapes(pub Vec<Pick>);

impl Global for RecentShapes {}

const COLUMNS: usize = 12;
const TILE: f32 = 28.;
/// The room for a picture in its tile.
const PICTURE: f32 = 18.;
const INK: u32 = 0x404040;

/// What a tile shows.
#[derive(Clone, Default)]
struct Drawn {
    lines: Vec<PathCmd>,
    width: f32,
    fills: Vec<PathCmd>,
}

fn drawn(pick: Pick) -> Drawn {
    let mut out = Drawn {
        width: 1.2,
        ..Drawn::default()
    };
    let Some(g) = ed_shapes::preset(pick.preset) else {
        return out;
    };
    let line = pick.is_line();
    // Shapes that are wider than high are shown so.
    let wide = pick.preset.contains("Rect") || pick.preset == "rect";
    let frame = match wide || line {
        true => Rect::new(0., 3., PICTURE, PICTURE - 6.),
        false => Rect::new(0., 0., PICTURE, PICTURE),
    };
    for part in g.outlines(frame, &[]) {
        if !part.stroke {
            continue;
        }
        let [start, end] = pick.arrows.map(|on| LineEnd {
            kind: if on { EndKind::Triangle } else { EndKind::None },
            ..LineEnd::default()
        });
        let ended = ed_shapes::with_ends(&part.cmds, out.width, start, end);
        out.lines.extend(ended.line);
        out.fills.extend(ended.heads.into_iter().flatten());
    }
    out
}

pub(crate) fn path(
    b: PathBuilder,
    cmds: &[PathCmd],
    at: gpui::Point<Pixels>,
) -> Option<gpui::Path> {
    let mut b = b;
    let to = |p: ed_render::Point| point(at.x + px(p.x), at.y + px(p.y));
    for c in cmds {
        match *c {
            PathCmd::MoveTo(p) => b.move_to(to(p)),
            PathCmd::LineTo(p) => b.line_to(to(p)),
            PathCmd::QuadTo(a, p) => b.curve_to(to(p), to(a)),
            PathCmd::CubicTo(c, d, p) => b.cubic_bezier_to(to(p), to(c), to(d)),
            PathCmd::Close => b.close(),
        }
    }
    b.build().ok()
}

fn picture(d: Rc<Drawn>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let ink = rgb(INK);
            if !d.lines.is_empty()
                && let Some(p) = path(PathBuilder::stroke(px(d.width)), &d.lines, bounds.origin)
            {
                window.paint_path(p, ink);
            }
            let rule = PathStyle::Fill(FillOptions {
                fill_rule: FillRule::NonZero,
            });
            if !d.fills.is_empty()
                && let Some(p) = path(
                    PathBuilder::fill().with_style(rule),
                    &d.fills,
                    bounds.origin,
                )
            {
                window.paint_path(p, ink);
            }
        },
    )
    .size(px(PICTURE))
}

fn tile(id: impl Into<ElementId>, d: Rc<Drawn>, name: SharedString, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .named(name.clone())
        .size(px(TILE))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(rgb(if on { theme::FOCUS } else { theme::PANEL }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .tooltip(crate::shell::ribbon::tip(name, "", ""))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(picture(d))
}

struct Tile {
    pick: Pick,
    drawn: Rc<Drawn>,
}

impl Tile {
    fn new(pick: Pick) -> Self {
        Self {
            pick,
            drawn: Rc::new(drawn(pick)),
        }
    }
}

/// The shapes by group, with the places of the first of each.
fn shapes(lines: bool, query: &str) -> Vec<(&'static str, Vec<Pick>)> {
    let query = query.trim().to_lowercase();
    // By its name, that of its group, and what others call it.
    let fits = |p: &Pick, group: Group| {
        let known = format!("{} {}", p.label(), group.label()).to_lowercase();
        let other = p.preset.to_lowercase();
        let mut words = query.split_whitespace();
        words.all(|q| known.split([' ', '-', ',']).any(|w| w.starts_with(q)) || other.contains(q))
    };
    let mut out = Vec::new();
    for group in Group::ALL {
        let all: Vec<Pick> = match group {
            Group::Other => continue,
            Group::Lines if !lines => continue,
            Group::Lines => LINES.iter().map(|l| l.0).collect(),
            _ => ed_shapes::gallery()
                .iter()
                .filter(|p| p.group == group)
                .map(|p| Pick::plain(p.name))
                .collect(),
        };
        let all: Vec<Pick> = all.into_iter().filter(|p| fits(p, group)).collect();
        if !all.is_empty() {
            out.push((group.label(), all));
        }
    }
    out
}

pub struct ShapePicker {
    find: Entity<Prompt>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Lines too, not only what has an area.
    lines: bool,
    recent: Vec<Tile>,
    groups: Vec<(&'static str, Vec<Tile>)>,
    /// Counted over all groups.
    at: usize,
    _watch: [Subscription; 2],
}

impl EventEmitter<Pick> for ShapePicker {}
impl EventEmitter<DismissEvent> for ShapePicker {}

impl Focusable for ShapePicker {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.find.focus_handle(cx)
    }
}

impl ShapePicker {
    /// Without `lines` it is for giving a shape another form.
    pub fn new(lines: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| Prompt::search("Find a shape", cx));
        let _watch = [
            cx.observe(&find, |this, find, cx| {
                let query = find.read(cx).text().to_owned();
                this.show(&query);
                cx.notify();
            }),
            cx.subscribe_in(&find, window, |this, _, key: &Pressed, window, cx| {
                match key {
                    Pressed::Enter => this.choose(cx),
                    Pressed::Down => window.focus(&this.focus, cx),
                    Pressed::Up => {}
                }
                cx.notify();
            }),
        ];
        let last = cx.try_global::<RecentShapes>().cloned().unwrap_or_default();
        let mut this = Self {
            find,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            lines,
            recent: last
                .0
                .into_iter()
                .filter(|p| lines || !p.is_line())
                .take(COLUMNS)
                .map(Tile::new)
                .collect(),
            groups: Vec::new(),
            at: 0,
            _watch,
        };
        this.show("");
        this
    }

    fn show(&mut self, query: &str) {
        self.at = 0;
        self.groups = shapes(self.lines, query)
            .into_iter()
            .map(|(name, all)| (name, all.into_iter().map(Tile::new).collect()))
            .collect();
    }

    fn picked(&self, at: usize) -> Option<Pick> {
        let mut all = self.groups.iter().flat_map(|g| &g.1);
        all.nth(at).map(|t| t.pick)
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.picked(self.at) {
            self.put(p, cx);
        }
    }

    fn put(&mut self, pick: Pick, cx: &mut Context<Self>) {
        let list = &mut cx.default_global::<RecentShapes>().0;
        list.retain(|p| *p != pick);
        list.insert(0, pick);
        list.truncate(2 * COLUMNS);
        cx.emit(pick);
    }

    /// The tile above or below the one marked.
    fn row(&self, down: bool) -> Option<usize> {
        // Where each row begins, and how long it is.
        let mut rows = Vec::new();
        let mut first = 0;
        for (_, all) in &self.groups {
            for r in all.chunks(COLUMNS) {
                rows.push((first, r.len()));
                first += r.len();
            }
        }
        let now = rows.iter().rposition(|r| r.0 <= self.at)?;
        let column = self.at - rows[now].0;
        let to = if down { now + 1 } else { now.checked_sub(1)? };
        let (start, len) = rows.get(to)?;
        Some(start + column.min(len - 1))
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.focus.is_focused(window);
        let count: usize = self.groups.iter().map(|g| g.1.len()).sum();
        match e.keystroke.key.as_str() {
            "escape" => cx.emit(DismissEvent),
            "tab" if here => window.focus(&self.find.focus_handle(cx), cx),
            "tab" => window.focus(&self.focus, cx),
            "enter" | "space" if here => self.choose(cx),
            "left" if here => self.at = self.at.saturating_sub(1),
            "right" if here => self.at = (self.at + 1).min(count.saturating_sub(1)),
            "down" if here => self.at = self.row(true).unwrap_or(self.at),
            "up" if here => match self.row(false) {
                Some(at) => self.at = at,
                None => window.focus(&self.find.focus_handle(cx), cx),
            },
            _ => return,
        }
        self.see();
        cx.stop_propagation();
        cx.notify();
    }

    /// Scrolls to the group of the shape marked.
    fn see(&self) {
        let mut first = 0;
        for (i, (_, all)) in self.groups.iter().enumerate() {
            first += all.len();
            if self.at < first {
                self.scroll.scroll_to_item(i);
                return;
            }
        }
    }
}

impl Render for ShapePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.find.read(cx).is_empty();
        let here = self.focus.is_focused(window);
        let recent: Vec<_> = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let pick = t.pick;
                tile(("last", i), t.drawn.clone(), pick.label().into(), false)
                    .on_click(cx.listener(move |this, _, _, cx| this.put(pick, cx)))
            })
            .collect();
        let mut i = 0;
        let mut groups = Vec::new();
        for (name, all) in &self.groups {
            let tiles: Vec<_> = all
                .iter()
                .map(|t| {
                    let (pick, at) = (t.pick, i);
                    i += 1;
                    let on = here && at == self.at || searching && !here && at == self.at;
                    tile(("shape", at), t.drawn.clone(), pick.label().into(), on)
                        .on_click(cx.listener(move |this, _, _, cx| this.put(pick, cx)))
                })
                .collect();
            groups.push(
                div()
                    .child(muted(*name))
                    .child(div().flex().flex_wrap().children(tiles)),
            );
        }
        let none = groups.is_empty();
        div()
            .id("shapes")
            .key_context("ShapePicker")
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .w(px(TILE * COLUMNS as f32 + 26.))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(search_field(self.find.clone()))
            .when(!recent.is_empty() && !searching, |d| {
                d.child(muted("Used last"))
                    .child(div().flex().children(recent))
            })
            .child(
                div()
                    .id("shape-tiles")
                    .track_focus(&self.focus)
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_color(rgb(if here { theme::FOCUS } else { theme::BORDER }))
                    .children(groups)
                    .when(none, |d| {
                        d.child(div().p_2().child(muted("Nothing found. Try another word.")))
                    }),
            )
    }
}

/// The icon chosen, by its name in [`ed_shapes::icon`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconPick(pub &'static str);

const ICON_COLUMNS: usize = 10;

pub struct IconPicker {
    find: Entity<Prompt>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    group: Option<usize>,
    shown: Vec<&'static Icon>,
    at: usize,
    _watch: [Subscription; 2],
}

impl EventEmitter<IconPick> for IconPicker {}
impl EventEmitter<DismissEvent> for IconPicker {}

impl Focusable for IconPicker {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.find.focus_handle(cx)
    }
}

/// An icon in a small square to be pressed.
pub fn icon_tile(id: impl Into<ElementId>, icon: &'static Icon) -> Stateful<Div> {
    let p = icon.paths(Rect::new(0., 0., PICTURE, PICTURE));
    let d = Drawn {
        lines: p.lines,
        width: p.width,
        fills: p.fills,
    };
    tile(id, Rc::new(d), icon.label().into(), false)
}

impl IconPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| Prompt::search("Find an icon", cx));
        let _watch = [
            cx.observe(&find, |this, find, cx| {
                let query = find.read(cx).text().to_owned();
                this.show(&query);
                cx.notify();
            }),
            cx.subscribe_in(&find, window, |this, _, key: &Pressed, window, cx| {
                match key {
                    Pressed::Enter => this.choose(this.at, cx),
                    Pressed::Down => window.focus(&this.focus, cx),
                    Pressed::Up => {}
                }
                cx.notify();
            }),
        ];
        let mut this = Self {
            find,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            group: None,
            shown: Vec::new(),
            at: 0,
            _watch,
        };
        this.show("");
        this
    }

    fn show(&mut self, query: &str) {
        self.at = 0;
        // A search goes through all of them.
        let group = self.group.filter(|_| query.trim().is_empty());
        self.shown = ed_shapes::find_icons(query)
            .into_iter()
            .filter(|i| group.is_none_or(|g| i.groups.iter().any(|x| usize::from(*x) == g)))
            .collect();
        self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(icon) = self.shown.get(i) {
            cx.emit(IconPick(icon.name));
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.focus.is_focused(window);
        let last = self.shown.len().saturating_sub(1);
        match e.keystroke.key.as_str() {
            "escape" => cx.emit(DismissEvent),
            "tab" if here => window.focus(&self.find.focus_handle(cx), cx),
            "tab" => window.focus(&self.focus, cx),
            "enter" | "space" if here => self.choose(self.at, cx),
            "left" if here => self.at = self.at.saturating_sub(1),
            "right" if here => self.at = (self.at + 1).min(last),
            "down" if here => self.at = (self.at + ICON_COLUMNS).min(last),
            "up" if here && self.at < ICON_COLUMNS => window.focus(&self.find.focus_handle(cx), cx),
            "up" if here => self.at -= ICON_COLUMNS,
            _ => return,
        }
        let row = self.at / ICON_COLUMNS;
        self.scroll
            .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }

    fn rows(&self, rows: Range<usize>, here: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let frame = Rect::new(0., 0., PICTURE, PICTURE);
        rows.map(|r| {
            let first = r * ICON_COLUMNS;
            let row = self.shown.iter().enumerate().skip(first);
            div()
                .flex()
                .children(row.take(ICON_COLUMNS).map(|(i, icon)| {
                    let p = icon.paths(frame);
                    let d = Drawn {
                        lines: p.lines,
                        width: p.width,
                        fills: p.fills,
                    };
                    let on = here && i == self.at;
                    tile(("icon", i), Rc::new(d), icon.label().into(), on)
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)))
                }))
        })
        .collect()
    }
}

impl Render for IconPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.find.read(cx).is_empty();
        let here = self.focus.is_focused(window);
        let names = std::iter::once(("All", None)).chain(
            ed_shapes::icon_groups()
                .iter()
                .enumerate()
                .map(|(i, name)| (*name, Some(i))),
        );
        let groups: Vec<_> = names
            .enumerate()
            .map(|(i, (name, group))| {
                let on = group == self.group && !searching;
                div()
                    .id(("icon-group", i))
                    .named(name)
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .truncate()
                    .cursor_pointer()
                    .map(|d| match on {
                        true => d.bg(rgb(theme::SELECTED)),
                        false => d.hover(|s| s.bg(rgb(theme::HOVER))),
                    })
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.group = group;
                        this.show("");
                        if !this.find.read(cx).is_empty() {
                            this.find.update(cx, |p, cx| p.set_text("", cx));
                        }
                        cx.notify();
                    }))
            })
            .collect();
        let count = self.shown.len();
        let list = uniform_list(
            "icon-rows",
            count.div_ceil(ICON_COLUMNS),
            cx.processor(move |this, range, _, cx| this.rows(range, here, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .id("icons")
            .key_context("IconPicker")
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(search_field(self.find.clone()))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .h(px(360.))
                    .child(
                        div()
                            .id("icon-groups")
                            .w(px(150.))
                            .flex_none()
                            .overflow_y_scroll()
                            .children(groups),
                    )
                    .child(
                        div()
                            .track_focus(&self.focus)
                            .w(px(TILE * ICON_COLUMNS as f32 + 14.))
                            .border_l_1()
                            .border_color(rgb(if here { theme::FOCUS } else { theme::BORDER }))
                            .map(|d| match count {
                                0 => d.child(
                                    div().p_2().child(muted("Nothing found. Try another word.")),
                                ),
                                _ => d.child(list),
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_found_by_the_start_of_words() {
        let found = |q: &str| -> Vec<&str> {
            let all = shapes(true, q).into_iter().flat_map(|g| g.1);
            all.map(|p| p.label()).collect()
        };
        assert_eq!(found("elbow dou"), ["Elbow Double Arrow"]);
        assert!(found("cube").contains(&"Cube"));
        assert_eq!(found("donut").len(), 1);
        assert_eq!(found("flowchart").len(), 28);
        assert!(found("zzz").is_empty());
    }

    #[test]
    fn a_shape_cannot_become_a_line() {
        let all: Vec<Pick> = shapes(false, "").into_iter().flat_map(|g| g.1).collect();
        assert!(all.len() > 150, "{}", all.len());
        assert!(all.iter().all(|p| !p.is_line()));
    }

    #[test]
    fn every_shape_has_a_picture_inside_its_tile() {
        for p in shapes(true, "").into_iter().flat_map(|g| g.1) {
            let d = drawn(p);
            assert!(!d.lines.is_empty(), "{}", p.preset);
            assert_eq!(p.arrows.contains(&true), !d.fills.is_empty());
        }
    }
}
