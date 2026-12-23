//! The ruler above the page. Margins, indents and tab stops are dragged
//! along it, and the page shows at once what they do; a click between them
//! sets a tab stop, and one dragged off the ruler is gone.

use ed_editor::rich::{Ruler, RulerMark};
use ed_model::doc::{TabAlign, TabLeader, TabStop, Twips};
use ed_ui::shell::ribbon::tip;
use ed_ui::theme::{self, rgb};
use ed_ui::units::{Unit, lengths};
use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, DispatchPhase, Entity, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Rgba, Window, canvas, div,
    fill, point, prelude::*, px, size,
};

use super::DocumentView;

const HEIGHT: f32 = 24.0;
/// Below this a mark is taken by its lower half.
const MIDDLE: f32 = 12.0;
/// How near the mouse must be to a mark.
const NEAR: f32 = 6.0;
/// The margins are taken this much outside the text, where no mark is.
const EDGE: f32 = 14.0;
/// A tab stop dragged this far below the ruler is taken away.
const OFF: f32 = 30.0;

const KINDS: [TabAlign; 4] = [
    TabAlign::Left,
    TabAlign::Center,
    TabAlign::Right,
    TabAlign::Decimal,
];

struct Drag {
    mark: RulerMark,
    /// The ruler when the mouse went down.
    ruler: Ruler,
    /// From the mark to the mouse then, in twips.
    off: Twips,
    /// Nothing happens until the mouse moves.
    to: Option<Twips>,
    gone: bool,
}

#[derive(Default)]
pub(super) struct RulerBar {
    pub shown: bool,
    /// Place in [`KINDS`] of the next stop.
    kind: usize,
    drag: Option<Drag>,
}

/// Twips of a small step, and how many of them make a number.
fn steps() -> (f32, usize, f32) {
    match lengths() {
        Unit::Inch => (1440.0 / 8.0, 8, 1.0),
        Unit::Point => (12.0 * 20.0, 6, 72.0),
        Unit::Mm => (1440.0 / 2.54 / 4.0, 4, 10.0),
        _ => (1440.0 / 2.54 / 4.0, 4, 1.0),
    }
}

/// The nearest small step from `start`.
fn snapped(at: Twips, start: Twips) -> Twips {
    let step = steps().0;
    start + (((at - start) as f32 / step).round() * step).round() as Twips
}

/// What is at `at` twips and `y` pixels below the ruler's top; `scale` is
/// pixels in a twip.
fn mark_at(r: &Ruler, at: Twips, y: f32, scale: f32) -> Option<RulerMark> {
    let far = |mark: Twips| (at - mark) as f32 * scale;
    let near = |mark: Twips| far(mark).abs() <= NEAR;
    if y < MIDDLE && near(r.first) {
        return Some(RulerMark::First);
    }
    if y >= MIDDLE {
        if near(r.left) {
            return Some(match y < MIDDLE + 7.0 {
                true => RulerMark::Hanging,
                false => RulerMark::Left,
            });
        }
        if near(r.right) {
            return Some(RulerMark::Right);
        }
        let start = r.column.0;
        let stop = r.tabs.iter().find(|t| near(start + t.pos));
        if let Some(t) = stop {
            return Some(RulerMark::Tab(t.pos));
        }
    }
    if r.margins && (-EDGE..0.0).contains(&far(r.column.0)) {
        return Some(RulerMark::LeftMargin);
    }
    if r.margins && (0.0..EDGE).contains(&far(r.column.1)) {
        return Some(RulerMark::RightMargin);
    }
    None
}

fn place_of(r: &Ruler, mark: RulerMark) -> Twips {
    match mark {
        RulerMark::LeftMargin => r.column.0,
        RulerMark::RightMargin => r.column.1,
        RulerMark::First => r.first,
        RulerMark::Hanging | RulerMark::Left => r.left,
        RulerMark::Right => r.right,
        RulerMark::Tab(pos) => r.column.0 + pos,
    }
}

/// What the mark under the mouse is called.
fn name_of(mark: RulerMark) -> &'static str {
    match mark {
        RulerMark::LeftMargin => "Left margin",
        RulerMark::RightMargin => "Right margin",
        RulerMark::First => "First line",
        RulerMark::Hanging => "All lines but the first",
        RulerMark::Left => "Left indent",
        RulerMark::Right => "Right indent",
        RulerMark::Tab(_) => "Tab stop: drag it down to take it away",
    }
}

impl DocumentView {
    /// Pixels in a twip, and where the paper starts in the window.
    fn ruler_scale(&self, ruler: &Ruler) -> Option<(f32, f32)> {
        let left = self.page_geometry()?.origin.x.as_f32();
        Some((self.zoom / 15.0, left + ruler.paper.0 * self.zoom))
    }

    pub(super) fn toggle_ruler(&mut self, cx: &mut Context<Self>) {
        self.ruler.shown = !self.ruler.shown;
        cx.notify();
    }

    fn ruler_down(&mut self, ev: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(ruler) = self.word_mut().and_then(|e| e.ruler()) else {
            return;
        };
        let Some((scale, left)) = self.ruler_scale(&ruler) else {
            return;
        };
        let at = ((ev.position.x.as_f32() - left) / scale).round() as Twips;
        let y = (ev.position.y - self.bounds.origin.y).as_f32() + HEIGHT;
        let mark = mark_at(&ruler, at, y, scale).or_else(|| {
            let inside = (ruler.column.0..ruler.column.1).contains(&at);
            let pos = snapped(at, ruler.column.0) - ruler.column.0;
            if !inside || pos <= 0 {
                return None;
            }
            let stop = TabStop {
                pos,
                align: KINDS[self.ruler.kind % KINDS.len()],
                leader: TabLeader::None,
            };
            self.word_edit(w, cx, |e| {
                e.change_tabs(None, Some(stop));
            });
            Some(RulerMark::Tab(pos))
        });
        let Some(mark) = mark else { return };
        // It may just have got a stop.
        let Some(ruler) = self.word_mut().and_then(|e| e.ruler()) else {
            return;
        };
        self.ruler.drag = Some(Drag {
            mark,
            off: at - place_of(&ruler, mark),
            ruler,
            to: None,
            gone: false,
        });
        cx.notify();
    }

    fn ruler_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.ruler.drag.take() else {
            return;
        };
        let Some((scale, left)) = self.ruler_scale(&drag.ruler) else {
            return;
        };
        let at = ((ev.position.x.as_f32() - left) / scale).round() as Twips - drag.off;
        let start = match drag.mark {
            RulerMark::LeftMargin => 0,
            RulerMark::RightMargin => (drag.ruler.paper.1 * 15.0).round() as Twips,
            _ => drag.ruler.column.0,
        };
        // Alt goes between the steps.
        let to = match ev.modifiers.alt {
            true => at,
            false => snapped(at, start),
        };
        let below = (ev.position.y - self.bounds.origin.y).as_f32();
        let gone = matches!(drag.mark, RulerMark::Tab(_)) && below > OFF;
        let same = drag.to.unwrap_or(place_of(&drag.ruler, drag.mark)) == to && drag.gone == gone;
        if !same {
            if let Some(e) = self.word_mut() {
                e.try_out(|e| {
                    match drag.mark {
                        RulerMark::Tab(pos) if gone => e.change_tabs(Some(pos), None),
                        mark => e.move_ruler_mark(&drag.ruler, mark, to),
                    };
                });
                e.show_guide((!gone).then_some(drag.ruler.paper.0 + to as f32 / 15.0));
            }
            cx.notify();
        }
        let to = if same { drag.to } else { Some(to) };
        self.ruler.drag = Some(Drag { to, gone, ..drag });
    }

    fn ruler_up(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.ruler.drag.take() else {
            return;
        };
        if let Some(e) = self.word_mut() {
            e.show_guide(None);
        }
        if let Some(to) = drag.to {
            self.word_edit(w, cx, |e| {
                match drag.mark {
                    RulerMark::Tab(pos) if drag.gone => e.change_tabs(Some(pos), None),
                    mark => e.move_ruler_mark(&drag.ruler, mark, to),
                };
            });
        }
        cx.notify();
    }

    pub(super) fn render_ruler(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.ruler.shown || !self.on_paper() || self.spread.is_some() {
            return None;
        }
        let bar = div()
            .id("ruler")
            .relative()
            .flex_none()
            .w_full()
            .h(px(HEIGHT))
            .overflow_hidden()
            .bg(rgb(theme::CANVAS));
        let Some(ruler) = self.word_mut().and_then(|e| e.ruler()) else {
            return Some(bar.into_any_element());
        };
        let Some((scale, left)) = self.ruler_scale(&ruler) else {
            return Some(bar.into_any_element());
        };
        let left = left - self.bounds.origin.x.as_f32();
        let (step, big, unit) = steps();
        let numbers = {
            let start = ruler.column.0 as f32;
            let whole = step * big as f32;
            let end = ruler.paper.1 * 15.0;
            let from = -(start / whole).floor() as i32;
            let to = ((end - start) / whole).floor() as i32;
            (from..=to).filter(|n| *n != 0).map(move |n| {
                let x = left + (start + n as f32 * whole) * scale;
                div()
                    .absolute()
                    .left(px(x - 15.0))
                    .top(px(5.0))
                    .w(px(30.0))
                    .text_center()
                    .text_size(px(10.0))
                    .line_height(px(14.0))
                    .text_color(rgb(theme::MUTED))
                    .child(format!("{}", n.unsigned_abs() as f32 * unit))
            })
        };
        let look = ruler.clone();
        let papers = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| paint_paper(&look, left, scale, bounds, window),
        );
        let look = ruler.clone();
        let view = cx.entity();
        let dragging = self.ruler.drag.is_some();
        let marks = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                paint_marks(&look, left, scale, bounds, window);
                if dragging {
                    follow(view, window);
                }
            },
        );
        let kind = self.ruler.kind % KINDS.len();
        let next = div()
            .id("tab-kind")
            .absolute()
            .left_0()
            .top_0()
            .size(px(HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .hover(|d| d.bg(rgb(theme::HOVER)))
            .text_size(px(12.0))
            .child(["L", "C", "R", "."][kind])
            .tooltip(tip(
                ["Left tab", "Center tab", "Right tab", "Decimal tab"][kind],
                "",
                "A click on the ruler sets a tab stop of this kind. Click here for the next kind.",
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|v, _, _, cx| {
                v.ruler.kind = (v.ruler.kind + 1) % KINDS.len();
                cx.notify();
            }));
        // A box over every mark, for the cursor and the name.
        let spots = {
            let tabs = ruler.tabs.iter().map(|t| RulerMark::Tab(t.pos));
            let margins = [RulerMark::LeftMargin, RulerMark::RightMargin];
            let margins = margins.into_iter().filter(|_| ruler.margins);
            let marks = [
                RulerMark::First,
                RulerMark::Hanging,
                RulerMark::Left,
                RulerMark::Right,
            ];
            let all = margins.chain(tabs).chain(marks).enumerate();
            let ruler = ruler.clone();
            all.map(move |(i, mark)| {
                let x = left + place_of(&ruler, mark) as f32 * scale;
                let (x, w, y, h) = match mark {
                    RulerMark::LeftMargin => (x - EDGE, EDGE, 0.0, HEIGHT),
                    RulerMark::RightMargin => (x, EDGE, 0.0, HEIGHT),
                    RulerMark::First => (x - NEAR, 2.0 * NEAR, 0.0, MIDDLE),
                    RulerMark::Hanging => (x - NEAR, 2.0 * NEAR, MIDDLE, 7.0),
                    RulerMark::Left => (x - NEAR, 2.0 * NEAR, MIDDLE + 7.0, HEIGHT - MIDDLE - 7.0),
                    _ => (x - NEAR, 2.0 * NEAR, MIDDLE, HEIGHT - MIDDLE),
                };
                div()
                    .id(("ruler-mark", i))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .when(!dragging, |d| {
                        d.tooltip(tip(name_of(mark), "", "Hold Alt to go between the steps."))
                    })
            })
        };
        let bar = bar
            .child(papers.absolute().size_full())
            .children(numbers)
            .child(marks.absolute().size_full())
            .children(spots)
            .child(next)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::ruler_down));
        Some(bar.into_any_element())
    }
}

/// The mouse belongs to the ruler until its button is up, wherever it is.
fn follow(view: Entity<DocumentView>, window: &mut Window) {
    let moving = view.clone();
    window.on_mouse_event(
        move |ev: &MouseMoveEvent, phase, w: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Capture {
                cx.stop_propagation();
                moving.update(cx, |v, cx| match ev.pressed_button {
                    Some(MouseButton::Left) => v.ruler_move(ev, cx),
                    _ => v.ruler_up(w, cx),
                });
            }
        },
    );
    window.on_mouse_event(
        move |ev: &MouseUpEvent, phase, w: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                view.update(cx, |v, cx| v.ruler_up(w, cx));
            }
        },
    );
}

fn quad(window: &mut Window, bounds: Bounds<Pixels>, r: [f32; 4], color: Rgba) {
    let at = bounds.origin + point(px(r[0]), px(r[1]));
    window.paint_quad(fill(Bounds::new(at, size(px(r[2]), px(r[3]))), color));
}

fn paint_paper(r: &Ruler, left: f32, scale: f32, bounds: Bounds<Pixels>, window: &mut Window) {
    let x = |t: Twips| left + t as f32 * scale;
    let end = left + r.paper.1 * 15.0 * scale;
    quad(
        window,
        bounds,
        [left, 4.0, end - left, 16.0],
        rgb(theme::BORDER),
    );
    let (a, b) = (x(r.column.0), x(r.column.1));
    quad(window, bounds, [a, 4.0, b - a, 16.0], rgb(theme::SURFACE));
    let (step, big, _) = steps();
    let start = r.column.0 as f32;
    let from = -(start / step).floor() as i32;
    let to = ((r.paper.1 * 15.0 - start) / step).floor() as i32;
    // Too near to each other they are only grey.
    let every = if step * scale < 3.0 { big as i32 } else { 1 };
    for n in (from..=to).filter(|n| n % every == 0 && n % big as i32 != 0) {
        let half = n % (big as i32 / 2).max(1) == 0;
        let h = if half { 6.0 } else { 3.0 };
        let at = left + (start + n as f32 * step) * scale;
        quad(
            window,
            bounds,
            [at.round(), 12.0 - h / 2.0, 1.0, h],
            rgb(theme::MUTED),
        );
    }
}

fn paint_marks(r: &Ruler, left: f32, scale: f32, bounds: Bounds<Pixels>, window: &mut Window) {
    let x = |t: Twips| left + t as f32 * scale;
    let mut shape = |points: &[(f32, f32)]| {
        let at = |p: &(f32, f32)| bounds.origin + point(px(p.0), px(p.1));
        let mut path = PathBuilder::fill();
        path.move_to(at(&points[0]));
        points[1..].iter().for_each(|p| path.line_to(at(p)));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(theme::WORD));
        }
    };
    let up = |x: f32| [(x, 12.0), (x + 5.0, 18.0), (x - 5.0, 18.0)];
    let first = x(r.first);
    shape(&[(first - 5.0, 3.0), (first + 5.0, 3.0), (first, 10.0)]);
    shape(&up(x(r.left)));
    shape(&up(x(r.right)));
    let left_x = x(r.left);
    shape(&[
        (left_x - 5.0, 19.0),
        (left_x + 5.0, 19.0),
        (left_x + 5.0, 23.0),
        (left_x - 5.0, 23.0),
    ]);
    for t in &r.tabs {
        let at = x(r.column.0 + t.pos).round();
        let color = rgb(theme::TEXT);
        quad(window, bounds, [at - 1.0, 13.0, 2.0, 7.0], color);
        let foot = match t.align {
            TabAlign::Left => [at - 1.0, 18.0, 7.0, 2.0],
            TabAlign::Right => [at - 6.0, 18.0, 7.0, 2.0],
            TabAlign::Center => [at - 5.0, 18.0, 10.0, 2.0],
            TabAlign::Decimal => {
                quad(window, bounds, [at + 3.0, 14.0, 2.0, 2.0], color);
                [at - 5.0, 18.0, 10.0, 2.0]
            }
            _ => continue,
        };
        quad(window, bounds, foot, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruler() -> Ruler {
        Ruler {
            paper: (0.0, 793.7),
            column: (1440, 10466),
            first: 1440,
            left: 1440,
            right: 10466,
            tabs: vec![TabStop {
                pos: 2000,
                align: TabAlign::Left,
                leader: TabLeader::None,
            }],
            margins: true,
        }
    }

    #[test]
    fn every_mark_can_be_taken() {
        let r = ruler();
        let at = |t: Twips, y: f32| mark_at(&r, t, y, 1.0 / 15.0);
        assert_eq!(at(1440, 3.0), Some(RulerMark::First));
        assert_eq!(at(1440, 14.0), Some(RulerMark::Hanging));
        assert_eq!(at(1440, 21.0), Some(RulerMark::Left));
        assert_eq!(at(10466, 14.0), Some(RulerMark::Right));
        assert_eq!(at(3440, 14.0), Some(RulerMark::Tab(2000)));
        assert_eq!(at(1440 - 150, 14.0), Some(RulerMark::LeftMargin));
        assert_eq!(at(10466 + 150, 3.0), Some(RulerMark::RightMargin));
        assert_eq!(at(5000, 14.0), None);
    }

    #[test]
    fn marks_go_in_quarters_of_a_centimetre() {
        // 142 twips are 2.5 mm.
        assert_eq!(snapped(1440 + 150, 1440), 1440 + 142);
        assert_eq!(snapped(1440 + 1130, 1440), 1440 + 1134);
        assert_eq!(snapped(1440 - 290, 1440), 1440 - 283);
    }
}
