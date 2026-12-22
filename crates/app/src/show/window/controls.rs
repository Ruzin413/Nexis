//! What lies over the slide in a show: what was drawn on it, the menu, all
//! slides to choose from, and the clock while it is practiced.

use ed_model::slides::{LinkTarget, SlideId};
use ed_render::{Point, Rect};
use gpui::{
    Action, AnyElement, Context, Div, KeyDownEvent, MouseButton, Pixels, Window, canvas, div,
    prelude::*, px, rgb, uniform_list,
};
use std::time::Instant;

use super::{DIM, PALE, ShowWindow, SlidePart, elapsed, fit};
use crate::show::ink::{self, Tool};
use crate::show::{
    EraseInk, ShowBlack, ShowExit, ShowNext, ShowPresenter, ShowPrev, ShowSlides, ShowStop,
    ShowWhite, UseArrow, UseEraser, UseHighlighter, UseLaser, UsePen,
};

const PANEL: u32 = 0x2B2B2B;
const LIT: u32 = 0x505050;
const LINE: u32 = 0x555555;
const ENTRY: f32 = 28.0;
const MENU: f32 = 250.0;
/// Slides side by side when all are shown.
pub(super) const ACROSS: usize = 5;
const PENS: [u32; 7] = [
    0xFF0000, 0xFF9900, 0xFFFF00, 0x00A651, 0x0070C0, 0xFFFFFF, 0x000000,
];

enum Entry {
    /// Its name, its key, whether it is on, and what it does.
    Does(&'static str, &'static str, bool, Box<dyn Action>),
    Line,
    Pens,
}

impl Entry {
    fn height(&self) -> f32 {
        match self {
            Entry::Line => 9.0,
            _ => ENTRY,
        }
    }
}

impl ShowWindow {
    pub(super) fn use_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.menu = None;
        self.show.update(cx, |s, cx| {
            // The same key once more puts it away.
            let now = s.ink.tool;
            s.ink.choose(if now == tool { Tool::Arrow } else { tool });
            s.set_timer(cx);
            cx.notify();
        });
    }

    pub(super) fn erase_all(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.show.update(cx, |s, cx| {
            if let Some(slide) = s.play.current() {
                s.ink.clear(slide);
                cx.notify();
            }
        });
    }

    /// Where a point of the window is on the slide, in slide pixels.
    pub(super) fn on_slide(
        &self,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<Point> {
        let area = (*self.area.borrow())?;
        let size = self.show.read(cx).play.pres.size;
        let (sw, sh) = (ed_slides::px(size.width), ed_slides::px(size.height));
        let (scale, corner) = fit(area.size.width.as_f32(), area.size.height.as_f32(), sw, sh);
        Some(Point::new(
            ((at.x - area.origin.x).as_f32() - corner.x) / scale,
            ((at.y - area.origin.y).as_f32() - corner.y) / scale,
        ))
    }

    /// The button went down; true when it draws or erases.
    pub(super) fn press_ink(
        &mut self,
        at: gpui::Point<Pixels>,
        light: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.on_slide(at, cx) else {
            return false;
        };
        self.show.update(cx, |s, cx| {
            let Some(slide) = s.play.current().filter(|_| s.blank.is_none()) else {
                return false;
            };
            if light {
                // Only while the button is down.
                s.ink.choose(Tool::Laser);
                s.ink.laser = Some(p);
            } else if matches!(s.ink.tool, Tool::Arrow | Tool::Laser) {
                return false;
            } else {
                s.ink.press(slide, p);
            }
            cx.notify();
            true
        })
    }

    pub(super) fn move_ink(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        if self.show.read(cx).ink.tool == Tool::Arrow {
            return;
        }
        let Some(p) = self.on_slide(at, cx) else {
            return;
        };
        self.show.update(cx, |s, cx| {
            let slide = s.play.current().filter(|_| s.blank.is_none());
            if slide.is_some_and(|slide| s.ink.go(slide, p)) {
                cx.notify();
            }
        });
    }

    pub(super) fn release_ink(&mut self, cx: &mut Context<Self>) {
        let held = std::mem::take(&mut self.light);
        self.show.update(cx, |s, cx| {
            s.ink.release();
            if held {
                s.ink.choose(Tool::Arrow);
                cx.notify();
            }
        });
    }

    /// What is drawn on the slide shown now.
    pub(super) fn ink(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.show.read(cx);
        let slide = s.play.current().filter(|_| s.blank.is_none())?;
        if s.ink.of(slide).is_empty() && s.ink.laser.is_none() {
            return None;
        }
        let show = self.show.clone();
        let size = s.play.pres.size;
        let (sw, sh) = (ed_slides::px(size.width), ed_slides::px(size.height));
        let layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                let (scale, corner) = fit(w, h, sw, sh);
                let ink = &show.read(cx).ink;
                ink::paint(ink.of(slide), ink.laser, (bounds, scale, corner), window);
            },
        );
        Some(layer.absolute().top_0().left_0().size_full())
    }

    // ---- The menu ----

    pub(super) fn open_menu(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = Some(at);
        cx.notify();
    }

    fn entries(&self, cx: &Context<Self>) -> Vec<Entry> {
        use Entry::{Does, Line, Pens};
        let s = self.show.read(cx);
        let tool = |t: Tool| s.ink.tool == t;
        let mut all = vec![
            Does("Next", "N", false, Box::new(ShowNext)),
            Does("Previous", "P", false, Box::new(ShowPrev)),
            Does("See All Slides", "G", false, Box::new(ShowSlides)),
            Line,
            Does("Arrow", "Ctrl+A", tool(Tool::Arrow), Box::new(UseArrow)),
            Does(
                "Laser Pointer",
                "Ctrl+L",
                tool(Tool::Laser),
                Box::new(UseLaser),
            ),
            Does("Pen", "Ctrl+P", tool(Tool::Pen), Box::new(UsePen)),
            Does(
                "Highlighter",
                "Ctrl+I",
                tool(Tool::Highlighter),
                Box::new(UseHighlighter),
            ),
            Pens,
            Does("Eraser", "Ctrl+E", tool(Tool::Eraser), Box::new(UseEraser)),
            Does("Erase All on the Slide", "E", false, Box::new(EraseInk)),
            Line,
            Does("Black Screen", "B", s.blank == Some(0), Box::new(ShowBlack)),
            Does(
                "White Screen",
                "W",
                s.blank == Some(0xFFFFFF),
                Box::new(ShowWhite),
            ),
            Does(
                "Presenter View",
                "V",
                self.presenter,
                Box::new(ShowPresenter),
            ),
        ];
        if s.play.goes_on_after().is_some() {
            all.push(Does("Wait Here", "S", s.held, Box::new(ShowStop)));
        }
        all.extend([Line, Does("End Show", "Esc", false, Box::new(ShowExit))]);
        all
    }

    pub(super) fn menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.menu?;
        let entries = self.entries(cx);
        let high = entries.iter().map(Entry::height).sum::<f32>() + 10.0;
        let room = window.viewport_size();
        let place = |at: Pixels, long: f32, room: Pixels| {
            let room = (room.as_f32() - long - 4.0).max(0.0);
            px(at.as_f32().min(room))
        };
        let rows = entries.into_iter().enumerate().map(|(i, e)| match e {
            Entry::Line => div()
                .h(px(1.0))
                .my_1()
                .mx_2()
                .bg(rgb(LINE))
                .into_any_element(),
            Entry::Pens => self.pens(cx).into_any_element(),
            Entry::Does(name, keys, on, does) => div()
                .id(("show-menu", i))
                .h(px(ENTRY))
                .flex()
                .items_center()
                .px_3()
                .gap_2()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(LIT)))
                .child(div().w(px(14.0)).child(if on { "\u{2713}" } else { "" }))
                .child(div().flex_1().child(name))
                .child(div().text_color(rgb(DIM)).text_size(px(12.0)).child(keys))
                .on_click(cx.listener(move |v, _, window, cx| {
                    v.menu = None;
                    cx.notify();
                    window.dispatch_action(does.boxed_clone(), cx);
                }))
                .into_any_element(),
        });
        let list = div()
            .absolute()
            .left(place(at.x, MENU, room.width))
            .top(place(at.y, high, room.height))
            .w(px(MENU))
            .py_1()
            .rounded_md()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .shadow_lg()
            .text_color(rgb(PALE))
            .text_size(px(14.0))
            .occlude()
            .children(rows);
        // A click anywhere else only closes it.
        let away =
            |v: &mut Self, _: &gpui::MouseDownEvent, _: &mut Window, cx: &mut Context<Self>| {
                v.menu = None;
                cx.notify();
            };
        let behind = div()
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(away))
            .on_mouse_down(MouseButton::Right, cx.listener(away));
        let all = div().absolute().top_0().left_0().size_full();
        Some(all.child(behind).child(list).into_any_element())
    }

    fn pens(&self, cx: &mut Context<Self>) -> Div {
        let now = self.show.read(cx).ink.pen;
        let dot = |color: u32| {
            div()
                .id(("show-pen", color as usize))
                .size(px(18.0))
                .rounded_full()
                .bg(rgb(color))
                .border_2()
                .border_color(rgb(if color == now { 0x4CC2FF } else { LINE }))
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.menu = None;
                    v.show.update(cx, |s, cx| {
                        s.ink.pen = color;
                        s.ink.choose(Tool::Pen);
                        s.set_timer(cx);
                        cx.notify();
                    });
                    cx.notify();
                }))
        };
        div()
            .h(px(ENTRY))
            .flex()
            .items_center()
            .gap_2()
            .pl(px(36.0))
            .children(PENS.map(dot))
    }

    // ---- All slides ----

    /// All slides over the show, to go to one.
    pub(super) fn all_slides(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.choosing {
            return None;
        }
        let pres = &self.show.read(cx).play.pres;
        let rows = pres.slide_ids().len().div_ceil(ACROSS);
        let ratio = pres.size.height as f32 / pres.size.width.max(1) as f32;
        let wide = ((window.viewport_size().width.as_f32() - 48.0) / ACROSS as f32).max(40.0);
        let list = uniform_list(
            "show-slides",
            rows,
            cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| v.slide_row(row, (wide, ratio), cx))
                    .collect::<Vec<_>>()
            }),
        );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .p_6()
                .bg(rgb(PANEL))
                .text_color(rgb(PALE))
                .occlude()
                .child(list.track_scroll(&self.scroll).size_full())
                .into_any_element(),
        )
    }

    fn slide_row(&self, row: usize, (wide, ratio): (f32, f32), cx: &mut Context<Self>) -> Div {
        let (slides, now) = self.show.update(cx, |s, _| {
            let ids = s.play.pres.slide_ids();
            let ids: Vec<(usize, SlideId)> = ids
                .iter()
                .copied()
                .enumerate()
                .skip(row * ACROSS)
                .take(ACROSS)
                .collect();
            let one = |(i, id): (usize, SlideId)| {
                let items = s.play.scene(id).map_or(0, |scene| scene.items.len());
                let hidden = s.play.pres.slide(id).is_some_and(|s| s.hidden);
                (i, id, items, hidden)
            };
            (
                ids.into_iter().map(one).collect::<Vec<_>>(),
                s.play.current(),
            )
        });
        let width = wide - 16.0;
        let tile = |(i, id, items, hidden): (usize, SlideId, usize, bool)| {
            div()
                .id(("show-slide", i))
                .p(px(8.0))
                .cursor_pointer()
                .child(
                    div()
                        .relative()
                        .w(px(width))
                        .h(px(width * ratio))
                        .border_2()
                        .border_color(rgb(if now == Some(id) { 0x4CC2FF } else { LINE }))
                        .hover(|s| s.border_color(gpui::white()))
                        .overflow_hidden()
                        .when(hidden, |d| d.opacity(0.5))
                        .child(SlidePart {
                            show: self.show.clone(),
                            painter: self.painter.clone(),
                            slide: id,
                            range: 0..items,
                            moved: (0.0, 0.0),
                            tints: [None; 3],
                            shift: (0.0, 0.0),
                            reveal: Rect::new(0.0, 0.0, 1.0, 1.0),
                        }),
                )
                .child(div().pt_1().text_size(px(13.0)).child(if hidden {
                    format!("{} (hidden)", i + 1)
                } else {
                    (i + 1).to_string()
                }))
                .on_click(cx.listener(move |v, _, _, cx| v.go_to(id, cx)))
        };
        div().flex().children(slides.into_iter().map(tile))
    }

    fn go_to(&mut self, slide: SlideId, cx: &mut Context<Self>) {
        self.choosing = false;
        self.show.update(cx, |s, _| s.blank = None);
        self.step(cx, |p, now| p.follow(&LinkTarget::Slide(slide), now));
        cx.notify();
    }

    /// The digits of a slide's number, before Enter.
    pub(super) fn type_number(&mut self, ev: &KeyDownEvent, _: &mut Window, _: &mut Context<Self>) {
        let k = &ev.keystroke;
        match k.key.as_str() {
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() && !k.modifiers.modified() => {
                if self.typed.len() < 6 {
                    self.typed.push_str(d);
                }
            }
            "enter" => {}
            _ => self.typed.clear(),
        }
    }

    /// Goes to the slide whose number was typed; false when there was none.
    pub(super) fn go_to_typed(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(number) = std::mem::take(&mut self.typed).parse::<usize>() else {
            return false;
        };
        let pres = &self.show.read(cx).play.pres;
        let ids = pres.slide_ids();
        let at = number.max(1).min(ids.len()).checked_sub(1);
        if let Some(id) = at.and_then(|i| ids.get(i)).copied() {
            self.go_to(id, cx);
        }
        true
    }

    // ---- Practicing ----

    /// The clock of a show that is practiced, in a corner of the screen.
    pub(super) fn clock(&self, cx: &mut Context<Self>) -> Option<Div> {
        let now = Instant::now();
        let clock = self.show.read(cx).clock.as_ref()?;
        let (slide, total, held) = (clock.slide(now), clock.total(now), clock.is_held());
        let button = |id: &'static str, name: &'static str| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(rgb(0x3A3A3A))
                .hover(|s| s.bg(rgb(LIT)))
                .cursor_pointer()
                .child(name)
        };
        let pause = button("rehearse-pause", if held { "Go On" } else { "Pause" });
        Some(
            div()
                .absolute()
                .top_3()
                .left_3()
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(rgb(PANEL))
                .text_color(rgb(PALE))
                .text_size(px(14.0))
                .occlude()
                .child(
                    button("rehearse-next", "Next")
                        .on_click(cx.listener(|v, _, _, cx| v.step(cx, |p, now| p.next(now)))),
                )
                .child(pause.on_click(
                    cx.listener(move |v, _, _, cx| v.time(cx, |c, now| c.hold(!held, now))),
                ))
                .child(
                    button("rehearse-again", "Slide Again")
                        .on_click(cx.listener(|v, _, _, cx| v.time(cx, |c, now| c.again(now)))),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .text_size(px(20.0))
                        .text_color(gpui::white())
                        .child(elapsed(slide)),
                )
                .child(
                    div()
                        .text_color(rgb(DIM))
                        .child(format!("All {}", elapsed(total))),
                ),
        )
    }

    fn time(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut crate::show::rehearse::Rehearsal, Instant),
    ) {
        self.show.update(cx, |s, cx| {
            if let Some(clock) = &mut s.clock {
                change(clock, Instant::now());
                cx.notify();
            }
        });
    }
}
