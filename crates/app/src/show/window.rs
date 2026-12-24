//! The windows of the slide show. The audience's window and the presenter's
//! share one [`Show`]; both can switch between the plain slide and the
//! presenter view with a key, for a PC with one screen.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ed_model::slides::{LinkTarget, MoveDirection, Presentation, ShowKind, ShowRange, SlideId};
use ed_render::{DisplayList, Rect, Scale};
use ed_slides::morph::By;
use ed_slides::{Shown, Tint, safe_url, tint_items};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, AsyncApp, Bounds, ContentMask, Context,
    CursorStyle, DisplayId, Div, Element, ElementId, Entity, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, SharedString, Stateful, Style, Task, TitlebarOptions, UniformListScrollHandle, Window,
    WindowBounds, WindowOptions, div, point, prelude::*, px, relative, rgb, size,
};

use super::change::{Part, Stills, layers};
use super::clips::Clips;
use super::ink::{Ink, Tool};
use super::morphing::Player;
use super::moved::Moved;
use super::play::{Effect, Moment, Play};
use super::rehearse::Rehearsal;
use super::{
    CONTEXT, EraseInk, Nav, Rehearsed, ShowBlack, ShowExit, ShowFirst, ShowLast, ShowMenu,
    ShowNext, ShowPresenter, ShowPrev, ShowSlides, ShowStop, ShowWhite, Start, Step, UseArrow,
    UseEraser, UseHighlighter, UseLaser, UsePen, fit,
};
use crate::canvas::Area;
use crate::paint::Painter;
use crate::view::AppShaper;

mod controls;
mod films;

const DARK: u32 = 0x202020;
const PALE: u32 = 0xE8E8E8;
const DIM: u32 = 0xA0A0A0;

/// The show all its windows look at.
pub struct Show {
    play: Play<AppShaper>,
    begun: Instant,
    windows: Vec<AnyWindowHandle>,
    /// A window still on its way when the show ends is not kept.
    ended: bool,
    /// Goes on by itself; replaced on every step.
    _timer: Option<Task<()>>,
    /// A plain screen instead of the slide.
    blank: Option<u32>,
    /// Does not go on by itself for now.
    held: bool,
    /// Runs by itself: neither clicks nor keys move it on.
    kiosk: bool,
    ink: Ink,
    clips: Clips,
    /// Looks after them while they play.
    _clips: Option<Task<()>>,
    /// The show is practiced.
    clock: Option<Rehearsal>,
    rehearsed: Option<Rehearsed>,
}

/// Opens the show, full screen unless it is one for a window. With a second
/// screen the audience gets that one and the presenter view opens on this
/// one, unless it is not wanted.
pub fn open(pres: Presentation, start: Start, shaper: AppShaper, cx: &mut App) {
    if start.kind == ShowKind::Window {
        return in_window(pres, start, "Slide Show - Nexis", shaper, cx);
    }
    let presenter = start.presenter && start.kind == ShowKind::Speaker;
    let show = begin(pres, start, shaper, cx);
    let screen = |d: Rc<dyn gpui::PlatformDisplay>| (Some(d.id()), d.bounds());
    let own = cx.primary_display().map(screen);
    let other = cx
        .displays()
        .into_iter()
        .map(screen)
        .find(|s| own.is_some_and(|own| own.0 != s.0));
    let own = own.unwrap_or_else(|| (None, Bounds::centered(None, size(px(1280.), px(720.)), cx)));
    cx.spawn(async move |cx| match other.filter(|_| presenter) {
        Some(other) => {
            open_window(&show, other, false, cx).await;
            // Last, so that it has the keys.
            open_window(&show, own, true, cx).await;
        }
        None => open_window(&show, own, false, cx).await,
    })
    .detach();
}

/// The show in a window like any other, to read it.
pub fn read(
    pres: Presentation,
    from: usize,
    beside: Option<PathBuf>,
    shaper: AppShaper,
    cx: &mut App,
) {
    let start = Start {
        from: Some(from),
        range: ShowRange::All,
        kind: ShowKind::Window,
        presenter: false,
        rehearsed: None,
        beside,
    };
    in_window(pres, start, "Reading View - Nexis", shaper, cx);
}

fn in_window(
    pres: Presentation,
    start: Start,
    title: &'static str,
    shaper: AppShaper,
    cx: &mut App,
) {
    let show = begin(pres, start, shaper, cx);
    let bounds = Bounds::centered(None, size(px(1100.), px(680.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Maximized(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        app_id: crate::app_id(),
        ..Default::default()
    };
    cx.spawn(async move |cx| show_window(&show, options, false, cx).await)
        .detach();
}

fn begin(pres: Presentation, start: Start, shaper: AppShaper, cx: &mut App) -> Entity<Show> {
    let now = Instant::now();
    let kiosk = start.kind == ShowKind::Kiosk;
    let nav = Nav::of(&pres, start.range, start.from, pres.show.again || kiosk);
    let first = nav.current().and_then(|i| pres.slide_ids().get(i).copied());
    let ink = Ink::new(first.map_or(0xFF0000, |id| pres.rgb(id, &pres.show.pen)));
    let mut play = Play::of(pres, nav, shaper, now);
    play.still = cx.reduce_motion();
    // Who practices says when it goes on.
    play.by_hand |= start.rehearsed.is_some();
    let clock = start.rehearsed.is_some();
    let clock = clock.then(|| Rehearsal::new(play.current(), now));
    let mut clips = Clips::default();
    clips.beside = start.beside;
    let show = cx.new(|_| Show {
        play,
        begun: now,
        windows: Vec::new(),
        ended: false,
        _timer: None,
        blank: None,
        held: false,
        kiosk,
        ink,
        clips,
        _clips: None,
        clock,
        rehearsed: start.rehearsed,
    });
    show.update(cx, |s, cx| s.set_timer(cx));
    show
}

async fn open_window(
    show: &Entity<Show>,
    (display_id, bounds): (Option<DisplayId>, Bounds<Pixels>),
    presenter: bool,
    cx: &mut AsyncApp,
) {
    if show.read_with(cx, |s, _| s.ended) {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Fullscreen(bounds)),
        titlebar: None,
        app_id: crate::app_id(),
        display_id,
        ..Default::default()
    };
    show_window(show, options, presenter, cx).await;
}

async fn show_window(
    show: &Entity<Show>,
    options: WindowOptions,
    presenter: bool,
    cx: &mut AsyncApp,
) {
    let shared = show.clone();
    let opened = cx.open_window(options, move |window, cx| {
        let mut painter = Painter::new(crate::options::GlyphMode::Atlas);
        // Nothing flashes in a show.
        painter.pictures.at_once = true;
        let view = cx.new(|cx| {
            cx.observe(&shared, |_, _, cx| cx.notify()).detach();
            ShowWindow {
                focus: cx.focus_handle(),
                painter: Rc::new(RefCell::new(painter)),
                area: Rc::default(),
                show: shared.clone(),
                presenter,
                hand: false,
                stills: RefCell::default(),
                morph: RefCell::default(),
                moved: RefCell::default(),
                pictures: RefCell::default(),
                notes_size: 20.0,
                _clock: None,
                menu: None,
                choosing: false,
                scroll: UniformListScrollHandle::new(),
                typed: String::new(),
                light: false,
            }
        });
        let closing = shared.clone();
        ed_ui::frame::on_close(window, cx, move |_, cx| {
            end(&closing, cx);
            true
        });
        view.update(cx, |v, cx| v.set_clock(cx));
        window.focus(&view.focus_handle(cx), cx);
        window.activate_window();
        view
    });
    match opened.await {
        Ok(handle) => {
            let ended = show.update(cx, |s, _| {
                s.windows.push(handle.into());
                s.ended
            });
            if ended {
                cx.update(|cx| end(show, cx));
            }
        }
        Err(e) => eprintln!("the slide show could not be opened: {e}"),
    }
}

/// Closes every window of the show, once the one asking is free.
fn end(show: &Entity<Show>, cx: &mut App) {
    let (windows, heard) = show.update(cx, |s, _| {
        s._timer = None;
        s.clips.stop();
        s.ended = true;
        let times = s.clock.take().map(|c| c.finish(Instant::now()));
        let heard = s.rehearsed.take().zip(times);
        (std::mem::take(&mut s.windows), heard)
    });
    cx.defer(move |cx| {
        for w in windows {
            w.update(cx, |_, window, _| window.remove_window()).ok();
        }
        if let Some((tell, times)) = heard {
            tell(times, cx);
        }
    });
}

impl Show {
    /// Waits for when the slide moves on by itself.
    fn set_timer(&mut self, cx: &mut Context<Self>) {
        // Nor does the slide leave while somebody draws on it.
        let stays = self.held || self.ink.draws();
        let wait = self.play.goes_on_after().filter(|_| !stays);
        self._timer = wait.map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |show, cx| {
                    show.step(|p, now| p.next(now), cx);
                })
                .ok();
            })
        });
    }

    fn step(
        &mut self,
        step: impl FnOnce(&mut Play<AppShaper>, Instant) -> Step,
        cx: &mut Context<Self>,
    ) {
        if self.blank.take().is_some() {
            // The slide comes back first, as it was.
            return cx.notify();
        }
        if step(&mut self.play, Instant::now()) == Step::Close {
            let show = cx.entity();
            cx.defer(move |cx| end(&show, cx));
            return;
        }
        if let Some(clock) = &mut self.clock {
            clock.enter(self.play.current(), Instant::now());
        }
        self.set_timer(cx);
        cx.notify();
    }
}

struct ShowWindow {
    focus: FocusHandle,
    painter: Rc<RefCell<Painter>>,
    /// Where the slide was painted last, to find links under the mouse.
    area: Rc<RefCell<Option<Bounds<Pixels>>>>,
    show: Entity<Show>,
    presenter: bool,
    /// The mouse is on a link.
    hand: bool,
    /// The pictures of the change with this number, for this many pixels.
    stills: RefCell<Option<((u64, u32), Stills)>>,
    /// The same for Morph; no player where the slides can only fade.
    morph: RefCell<Option<((u64, u32), Option<Player>)>>,
    moved: RefCell<Moved>,
    /// Those of videos that were shown last.
    pictures: RefCell<Vec<std::sync::Arc<gpui::RenderImage>>>,
    notes_size: f32,
    _clock: Option<Task<()>>,
    /// Where the menu is open.
    menu: Option<gpui::Point<Pixels>>,
    /// All slides are shown, to go to one.
    choosing: bool,
    scroll: UniformListScrollHandle,
    /// The digits of a slide's number.
    typed: String,
    /// The laser is on only while the button is down.
    light: bool,
}

impl ShowWindow {
    fn step(
        &mut self,
        cx: &mut Context<Self>,
        step: impl FnOnce(&mut Play<AppShaper>, Instant) -> Step,
    ) {
        self.show.update(cx, |s, cx| s.step(step, cx));
    }

    /// Whether keys and clicks move the show; what lies over it goes away.
    fn moves(&mut self, cx: &mut Context<Self>) -> bool {
        if self.menu.take().is_some() || std::mem::take(&mut self.choosing) {
            cx.notify();
        }
        !self.show.read(cx).kiosk
    }

    fn next(&mut self, _: &ShowNext, _: &mut Window, cx: &mut Context<Self>) {
        if self.moves(cx) && !self.go_to_typed(cx) {
            self.step(cx, |p, now| p.next(now));
        }
    }

    fn prev(&mut self, _: &ShowPrev, _: &mut Window, cx: &mut Context<Self>) {
        if self.moves(cx) {
            self.step(cx, |p, now| p.prev(now));
        }
    }

    fn first(&mut self, _: &ShowFirst, _: &mut Window, cx: &mut Context<Self>) {
        if !self.moves(cx) {
            return;
        }
        self.step(cx, |p, now| {
            p.first(now);
            Step::End
        });
    }

    fn last(&mut self, _: &ShowLast, _: &mut Window, cx: &mut Context<Self>) {
        if !self.moves(cx) {
            return;
        }
        self.step(cx, |p, now| {
            p.last(now);
            Step::End
        });
    }

    /// Esc puts away what lies over the slide first, then the pen.
    fn exit(&mut self, _: &ShowExit, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() || std::mem::take(&mut self.choosing) {
            return cx.notify();
        }
        if self.show.read(cx).ink.tool != Tool::Arrow {
            return self.use_tool(Tool::Arrow, cx);
        }
        end(&self.show, cx);
    }

    /// Stops a show that goes on by itself, or has it go on again.
    fn hold(&mut self, _: &ShowStop, _: &mut Window, cx: &mut Context<Self>) {
        self.show.update(cx, |s, cx| {
            s.held = !s.held;
            s.set_timer(cx);
            cx.notify();
        });
    }

    fn choose_slide(&mut self, _: &ShowSlides, _: &mut Window, cx: &mut Context<Self>) {
        if self.show.read(cx).kiosk {
            return;
        }
        self.menu = None;
        self.choosing = !self.choosing;
        if let Some(now) = self.show.read(cx).play.at() {
            let row = now / controls::ACROSS;
            self.scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn toggle_presenter(&mut self, _: &ShowPresenter, _: &mut Window, cx: &mut Context<Self>) {
        self.presenter = !self.presenter;
        self.set_clock(cx);
        cx.notify();
    }

    fn blank(&mut self, color: u32, cx: &mut Context<Self>) {
        self.show.update(cx, |s, cx| {
            s.blank = match s.blank {
                Some(_) => None,
                None => Some(color),
            };
            cx.notify();
        });
    }

    /// The presenter's clocks move once a second.
    fn set_clock(&mut self, cx: &mut Context<Self>) {
        let runs = self.presenter || self.show.read(cx).clock.is_some();
        self._clock = runs.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
    }

    /// The link under a point of the window.
    fn link_at(&self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> Option<LinkTarget> {
        let p = self.on_slide(at, cx)?;
        self.show.update(cx, |s, _| match s.blank {
            Some(_) => None,
            None => s.play.link(p, Instant::now()),
        })
    }

    /// The shape under a point of the window that plays effects when clicked.
    fn trigger_at(&self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> Option<usize> {
        let p = self.on_slide(at, cx)?;
        self.show.update(cx, |s, _| match s.blank {
            Some(_) => None,
            None => s.play.trigger(p, Instant::now()),
        })
    }

    /// Opens a file that a shape leads to. A presentation from somebody else
    /// must not start anything by itself, so the user is asked.
    fn open_file(&self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Open this file?",
            Some(&format!(
                "{path}\n\nThe presentation wants to open it. Open only files you know."
            )),
            &["Open", "Cancel"],
            cx,
        );
        cx.spawn(async move |_, cx| {
            if let Ok(0) = answer.await {
                cx.update(|cx| ed_ui::outside::open_file(std::path::Path::new(&path), cx));
            }
        })
        .detach();
    }

    fn click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let kiosk = self.show.read(cx).kiosk;
        if ev.button == MouseButton::Right {
            if !kiosk {
                self.open_menu(ev.position, cx);
            }
            return;
        }
        self.light = ev.modifiers.control && !kiosk;
        if self.press_ink(ev.position, self.light, cx) {
            return;
        }
        match self.link_at(ev.position, cx) {
            Some(LinkTarget::Url(url)) => {
                if safe_url(&url) {
                    ed_ui::outside::open_url(&url, cx);
                }
            }
            Some(LinkTarget::File(path)) => self.open_file(path, window, cx),
            Some(LinkTarget::Other(_)) => {}
            Some(target) => self.step(cx, move |p, now| p.follow(&target, now)),
            None => {
                if let Some(trigger) = self.trigger_at(ev.position, cx) {
                    return self.step(cx, move |p, now| p.fire(trigger, now));
                }
                if let Some(shape) = self.clip_at(ev.position, cx) {
                    return self.show.update(cx, |s, cx| s.call_clip(shape, cx));
                }
                let s = self.show.read(cx);
                if !kiosk && (s.blank.is_some() || s.play.moves_on_click()) {
                    self.step(cx, |p, now| p.next(now));
                }
            }
        }
    }

    fn hover(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.move_ink(ev.position, cx);
        let hand = self.link_at(ev.position, cx).is_some()
            || self.trigger_at(ev.position, cx).is_some()
            || self.clip_at(ev.position, cx).is_some();
        if hand != self.hand {
            self.hand = hand;
            cx.notify();
        }
    }

    // ---- Drawing ----

    /// A slide at a moment: one element for each part that shows its own
    /// way, `shift` widths and heights from its place. Only the `reveal`
    /// part of it shows, a box in fractions of the slide.
    fn slide(
        &self,
        moment: Moment,
        shift: (f32, f32),
        reveal: Rect,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let parts = self.show.update(cx, |s, _| s.play.parts(moment));
        let films = self.films(moment.slide, cx);
        let size = self.show.read(cx).play.pres.size;
        let page = (ed_slides::px(size.width), ed_slides::px(size.height));
        parts
            .into_iter()
            .flat_map(|(range, shown)| {
                let own = films
                    .iter()
                    .filter(|f| range.start <= f.range.start && f.range.end <= range.end);
                let own: Vec<_> = own.collect();
                if let [film] = own[..]
                    && film.hidden
                    && film.range == range
                {
                    return Vec::new();
                }
                let plain = Shown {
                    tints: [None; 3],
                    ..shown
                };
                if !plain.is_simple() {
                    return self.moved(moment.slide, range, (shown, shift), window, cx);
                }
                let drawn = |range| SlidePart {
                    show: self.show.clone(),
                    painter: self.painter.clone(),
                    slide: moment.slide,
                    range,
                    moved: (shown.dx, shown.dy),
                    tints: shown.tints,
                    shift,
                    reveal,
                };
                let mut part = div().absolute().size_full().opacity(shown.alpha);
                let mut from = range.start;
                // A video lies over its own picture and under what is above
                // that.
                for f in own {
                    let to = if f.hidden { f.range.start } else { f.range.end };
                    part = part.child(drawn(from..to));
                    if !f.hidden && shift == (0.0, 0.0) {
                        part = part.children(f.layer(page));
                    }
                    from = f.range.end;
                }
                vec![part.child(drawn(from..range.end))]
            })
            .collect()
    }

    /// The items of one shape that is not simply in its place, as layers.
    fn moved(
        &self,
        slide: SlideId,
        range: std::ops::Range<usize>,
        (mut shown, shift): (Shown, (f32, f32)),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let shown_in = match (*self.area.borrow(), self.presenter) {
            (Some(b), true) => b.size,
            _ => window.viewport_size(),
        };
        self.show.update(cx, |s, _| {
            let size = &s.play.pres.size;
            let page = (ed_slides::px(size.width), ed_slides::px(size.height));
            shown.dx += shift.0 * page.0;
            shown.dy += shift.1 * page.1;
            let Some(scene) = s.play.scene(slide) else {
                return Vec::new();
            };
            let (w, h) = (shown_in.width.as_f32(), shown_in.height.as_f32());
            let (fitted, _) = fit(w, h, page.0, page.1);
            let with = (s.play.renderer.shaper(), Some(&s.play.pres.media));
            let mut moved = self.moved.borrow_mut();
            let mut painter = self.painter.borrow_mut();
            let scale = fitted * window.scale_factor();
            moved.part((slide, range), &shown, &scene, scale, &mut painter, with)
        })
    }

    /// What the audience sees, filling its parent.
    fn screen(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let now = Instant::now();
        let all = Rect::new(0.0, 0.0, 1.0, 1.0);
        let screen = div().relative().size_full().bg(rgb(0)).overflow_hidden();
        let (size, scale) = (window.viewport_size(), window.scale_factor());
        let dots = [size.width, size.height].map(|l| (l.as_f32() * scale).ceil() as u32);
        self.show.update(cx, |s, cx| {
            // Two windows can show the slide; the larger one counts.
            let most = &mut s.clips.most;
            *most = (most.0.max(dots[0]), most.1.max(dots[1]));
            s.play_clips(now, cx);
        });
        self.drop_films(window, cx);
        let (blank, moving) = {
            let s = self.show.read(cx);
            (s.blank, s.play.moving(now) || s.clips.moves())
        };
        if let Some(color) = blank {
            return screen.bg(rgb(color));
        }
        if moving {
            window.request_animation_frame();
        }
        let Some(moment) = self.show.read(cx).play.moment(now) else {
            return screen.child(
                div()
                    .w_full()
                    .pt_10()
                    .text_center()
                    .text_color(gpui::white())
                    .child("End of slide show, click to exit."),
            );
        };
        let change = self.show.read(cx).play.change(now);
        let change = change.map(|(c, k)| (c.from, c.effect.clone(), c.number, k));
        let Some((from, effect, number, k)) = change else {
            if let Some((_, stills)) = self.stills.take() {
                stills.drop_from(window);
            }
            if let Some((_, Some(player))) = self.morph.take() {
                player.drop_from(window);
            }
            return screen
                .children(self.slide(moment, (0.0, 0.0), all, window, cx))
                .children(self.whole_film(cx));
        };
        let left = from.map(|id| self.show.update(cx, |s, _| s.play.left(id)));
        let old = |shift, window: &Window, cx: &mut Context<Self>| match left {
            Some(m) => self.slide(m, shift, all, window, cx),
            None => Vec::new(),
        };
        let layer = |parts: Vec<Div>, alpha: f32| {
            div().absolute().size_full().opacity(alpha).children(parts)
        };
        let effect = match (effect, left) {
            (Effect::Morph(by), Some(left)) => {
                match self.morph(number, (left, moment), by, k, window, cx) {
                    Some(layers) => return screen.children(layers),
                    None => Effect::Fade,
                }
            }
            (effect, _) => effect,
        };
        match effect {
            Effect::Fade | Effect::Morph(_) => screen
                .children(old((0.0, 0.0), window, cx))
                .child(layer(self.slide(moment, (0.0, 0.0), all, window, cx), k)),
            Effect::ThroughBlack if k < 0.5 => {
                screen.child(layer(old((0.0, 0.0), window, cx), 1.0 - 2.0 * k))
            }
            Effect::ThroughBlack => screen.child(layer(
                self.slide(moment, (0.0, 0.0), all, window, cx),
                2.0 * k - 1.0,
            )),
            Effect::Push(way) => {
                // Quick at first, then settling.
                let k = 1.0 - (1.0 - k).powi(3);
                let (x, y) = match way {
                    MoveDirection::Left => (-1.0, 0.0),
                    MoveDirection::Right => (1.0, 0.0),
                    MoveDirection::Up => (0.0, -1.0),
                    MoveDirection::Down => (0.0, 1.0),
                };
                screen
                    .children(old((x * k, y * k), window, cx))
                    .children(self.slide(moment, (x * (k - 1.0), y * (k - 1.0)), all, window, cx))
            }
            Effect::Pieces(key) => {
                let (stills, k) = self.stills(number, &key, (left, moment), k, window, cx);
                let size = self.show.read(cx).play.pres.size;
                let page = (ed_slides::px(size.width), ed_slides::px(size.height));
                screen.children(layers(&key, k, page, number, &stills, window))
            }
        }
    }

    /// How large the slide is, and the pixels its pictures get per slide
    /// pixel.
    fn pixels(&self, window: &Window, cx: &Context<Self>) -> ((f32, f32), f32) {
        let shown = match (*self.area.borrow(), self.presenter) {
            (Some(b), true) => b.size,
            _ => window.viewport_size(),
        };
        let size = self.show.read(cx).play.pres.size;
        let page = (ed_slides::px(size.width), ed_slides::px(size.height));
        let (scale, _) = fit(shown.width.as_f32(), shown.height.as_f32(), page.0, page.1);
        let most = (8e6 / (page.0 * page.1).max(1.0)).sqrt();
        (page, (scale * window.scale_factor()).min(most))
    }

    /// A moment of Morph, `None` if the slides can only fade. Getting ready
    /// does not count as time.
    fn morph(
        &self,
        number: u64,
        (old, new): (Moment, Moment),
        by: By,
        k: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<Div>> {
        let (page, scale) = self.pixels(window, cx);
        let id = (number, (page.0 * scale).ceil().max(1.0) as u32);
        let mut kept = self.morph.borrow_mut();
        let mut k = k;
        if kept.as_ref().is_none_or(|(kept, _)| *kept != id) {
            let first = kept.as_ref().is_none_or(|(kept, _)| kept.0 != number);
            if let Some((_, Some(player))) = kept.take() {
                player.drop_from(window);
            }
            let painter = self.painter.clone();
            let player = self.show.update(cx, |s, _| {
                let morph = s.play.morph(old, new, by)?;
                let media = Rc::new(s.play.pres.media.clone());
                Some(Player::new(morph, media, painter, scale))
            });
            if first {
                self.show
                    .update(cx, |s, _| s.play.restart_change(Instant::now()));
                k = 0.0;
            }
            *kept = Some((id, player));
        }
        let player = kept.as_mut()?.1.as_mut()?;
        Some(player.layers(k))
    }

    /// The pictures for a change, and how far it is: drawing them the first
    /// time does not count.
    fn stills(
        &self,
        number: u64,
        key: &str,
        (old, new): (Option<Moment>, Moment),
        k: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Stills, f32) {
        let (page, scale) = self.pixels(window, cx);
        let across = (page.0 * scale).ceil().max(1.0) as usize;
        let down = (page.1 * scale).ceil().max(1.0) as usize;
        let id = (number, across as u32);
        let mut kept = self.stills.borrow_mut();
        if let Some((_, stills)) = kept.as_ref().filter(|(kept, _)| *kept == id) {
            return (stills.clone(), k);
        }
        let first = kept.as_ref().is_none_or(|(kept, _)| kept.0 != number);
        if let Some((_, old)) = kept.take() {
            old.drop_from(window);
        }
        let stills = self.show.update(cx, |s, _| {
            let draw = |is_new: bool, part: Part| {
                let m = if is_new { new } else { old? };
                let items = s.play.items(m, part);
                let with = (s.play.renderer.shaper(), Some(&s.play.pres.media));
                let mut painter = self.painter.borrow_mut();
                let below = ed_render::Color(if part == Part::Content { 0 } else { 0xFF });
                let area = Area {
                    left: 0,
                    top: 0,
                    width: across,
                    height: down,
                };
                Some(painter.drawn_on(&items, scale, area, below, with))
            };
            let stills = Stills::of(key, draw);
            if first {
                s.play.restart_change(Instant::now());
            }
            stills
        });
        *kept = Some((id, stills.clone()));
        (stills, if first { 0.0 } else { k })
    }

    fn remember_area(&self) -> impl IntoElement {
        let area = self.area.clone();
        gpui::canvas(
            move |bounds, _, _| *area.borrow_mut() = Some(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// The slide the mouse works on.
    fn stage(&self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let tool = self.show.read(cx).ink.tool;
        div()
            .id("stage")
            .relative()
            .size_full()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::click))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| v.release_ink(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| v.release_ink(cx)),
            )
            .on_mouse_move(cx.listener(Self::hover))
            .map(|d| match tool {
                Tool::Pen | Tool::Highlighter | Tool::Eraser => d.cursor(CursorStyle::Crosshair),
                _ if self.hand => d.cursor(CursorStyle::PointingHand),
                _ => d,
            })
            .child(self.remember_area())
            .child(self.screen(window, cx))
            .children(self.ink(cx))
    }

    fn presenter_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (begun, (n, all), upcoming, notes, ratio, ended) = {
            let s = self.show.read(cx);
            let slide = s.play.current().and_then(|id| s.play.pres.slide(id));
            let notes = slide.and_then(|s| s.notes.clone()).unwrap_or_default();
            let page = &s.play.pres.size;
            let ratio = page.width as f32 / page.height.max(1) as f32;
            let ended = slide.is_none();
            (
                s.begun,
                s.play.place(),
                s.play.upcoming(),
                notes,
                ratio,
                ended,
            )
        };
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(0x3A3A3A))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x505050)))
                .child(label)
        };
        let place = match ended {
            true => "End of the show".to_string(),
            false => format!("Slide {n} of {all}"),
        };
        let top = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_4()
            .px_5()
            .h(px(52.))
            .child(
                div()
                    .text_size(px(24.))
                    .text_color(gpui::white())
                    .child(elapsed(begun.elapsed())),
            )
            .child(
                button("again", "Restart timer").on_click(cx.listener(|v, _, _, cx| {
                    v.show.update(cx, |s, cx| {
                        s.begun = Instant::now();
                        cx.notify();
                    });
                })),
            )
            .child(div().flex_1())
            .child(place);
        let next: AnyElement = match upcoming {
            Some(m) => {
                let whole = Rect::new(0.0, 0.0, 1.0, 1.0);
                div()
                    .relative()
                    .size_full()
                    .children(self.slide(m, (0.0, 0.0), whole, window, cx))
                    .into_any_element()
            }
            None => div()
                .p_4()
                .text_color(rgb(DIM))
                .child("End of the show")
                .into_any_element(),
        };
        let resize = |by: f32| {
            cx.listener(move |v: &mut Self, _: &gpui::ClickEvent, _, cx| {
                v.notes_size = (v.notes_size + by).clamp(12.0, 48.0);
                cx.notify();
            })
        };
        let (smaller, larger) = (resize(-2.0), resize(2.0));
        let lines = notes.split('\n').map(|l| {
            // An empty line keeps its height.
            div().child(SharedString::from(
                if l.is_empty() { " " } else { l }.to_string(),
            ))
        });
        let empty = notes
            .is_empty()
            .then(|| div().text_color(rgb(DIM)).child("This slide has no notes."));
        let notes = div()
            .id("notes")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .text_size(px(self.notes_size))
            .children(empty)
            .children(lines);
        let height = window.viewport_size().height.as_f32();
        let side = (height * 0.30 * ratio).min(window.viewport_size().width.as_f32() * 0.38);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK))
            .text_color(rgb(PALE))
            .text_size(px(15.))
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_5()
                    .px_5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.stage(window, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(side))
                            .h_full()
                            .gap_2()
                            .child("Next")
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(side))
                                    .h(px(side / ratio.max(0.1)))
                                    .bg(rgb(0))
                                    .overflow_hidden()
                                    .child(next),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .pt_2()
                                    .child(div().flex_1().child("Notes"))
                                    .child(button("smaller", "A-").on_click(smaller))
                                    .child(button("larger", "A+").on_click(larger)),
                            )
                            .child(notes),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .px_5()
                    .h(px(56.))
                    .child(
                        button("show-back", "Previous")
                            .on_click(cx.listener(|v, _, _, cx| v.step(cx, |p, now| p.prev(now)))),
                    )
                    .child(
                        button("show-on", "Next")
                            .on_click(cx.listener(|v, _, _, cx| v.step(cx, |p, now| p.next(now)))),
                    )
                    .child(
                        button("show-black", "Black screen")
                            .on_click(cx.listener(|v, _, _, cx| v.blank(0, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_color(rgb(DIM))
                            .child("V switches between this view and the slide"),
                    )
                    .child(
                        button("show-end", "End show")
                            .on_click(cx.listener(|v, _, w, cx| v.exit(&ShowExit, w, cx))),
                    ),
            )
    }
}

/// `1:02:03`, or `2:03` within the first hour.
pub fn elapsed(d: Duration) -> String {
    let s = d.as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl Focusable for ShowWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ShowWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.moved.borrow_mut().next_frame(window);
        let root = div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(rgb(0))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::exit))
            .on_action(cx.listener(Self::toggle_presenter))
            .on_action(cx.listener(|v, _: &ShowBlack, _, cx| v.blank(0, cx)))
            .on_action(cx.listener(|v, _: &ShowWhite, _, cx| v.blank(0xFFFFFF, cx)))
            .on_action(cx.listener(Self::hold))
            .on_action(cx.listener(Self::choose_slide))
            .on_action(cx.listener(|v, _: &ShowMenu, window, cx| {
                let room = window.viewport_size();
                v.open_menu(point(room.width / 3.0, room.height / 4.0), cx);
            }))
            .on_action(cx.listener(|v, _: &UseArrow, _, cx| v.use_tool(Tool::Arrow, cx)))
            .on_action(cx.listener(|v, _: &UseLaser, _, cx| v.use_tool(Tool::Laser, cx)))
            .on_action(cx.listener(|v, _: &UsePen, _, cx| v.use_tool(Tool::Pen, cx)))
            .on_action(
                cx.listener(|v, _: &UseHighlighter, _, cx| v.use_tool(Tool::Highlighter, cx)),
            )
            .on_action(cx.listener(|v, _: &UseEraser, _, cx| v.use_tool(Tool::Eraser, cx)))
            .on_action(cx.listener(|v, _: &EraseInk, _, cx| v.erase_all(cx)))
            .capture_key_down(cx.listener(Self::type_number));
        let root = if self.presenter {
            root.child(self.presenter_view(window, cx))
        } else {
            root.child(self.stage(window, cx))
        };
        let root = root
            .children(self.clock(cx))
            .children(self.all_slides(window, cx))
            .children(self.menu(window, cx));
        let Some(strip) = ed_ui::frame::strip("Nexis", window) else {
            return root;
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(strip)
            .child(div().relative().flex_1().min_h_0().child(root))
            .children(ed_ui::frame::edges(window))
    }
}

type Tints = [Option<(Tint, f32)>; 3];

/// Some of a slide's items, fitted in the element.
struct SlidePart {
    show: Entity<Show>,
    painter: Rc<RefCell<Painter>>,
    slide: SlideId,
    range: std::ops::Range<usize>,
    /// Slide pixels an animation has it away from its place.
    moved: (f32, f32),
    tints: Tints,
    /// The same for the whole slide, in its widths and heights.
    shift: (f32, f32),
    reveal: Rect,
}

impl Element for SlidePart {
    type RequestLayoutState = ();
    type PrepaintState = (DisplayList, Bounds<Pixels>);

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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        self.show.update(cx, |s, _| {
            let page = &s.play.pres.size;
            let (sw, sh) = (ed_slides::px(page.width), ed_slides::px(page.height));
            let (scale, corner) = fit(w, h, sw, sh);
            let to = Scale {
                s: scale,
                dx: corner.x + (self.moved.0 + self.shift.0 * sw) * scale,
                dy: corner.y + (self.moved.1 + self.shift.1 * sh) * scale,
            };
            let items = s
                .play
                .scene(self.slide)
                .and_then(|scene| Some(to.items(scene.items.get(self.range.clone())?)));
            // Nothing shows beside the slide, nor of a wipe's other part.
            let r = self.reveal;
            let seen = Bounds::new(
                point(
                    bounds.origin.x + px(corner.x + r.x * sw * scale),
                    bounds.origin.y + px(corner.y + r.y * sh * scale),
                ),
                size(px(r.w * sw * scale), px(r.h * sh * scale)),
            );
            let mut items: Vec<_> = items.unwrap_or_default();
            if self.tints != [None; 3] {
                tint_items(&mut items, &self.tints);
            }
            (DisplayList { items }, seen)
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (list, seen): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = ContentMask { bounds: *seen };
        window.with_content_mask(Some(mask), |window| {
            self.show.update(cx, |s, cx| {
                let shaper = s.play.renderer.shaper();
                let media = Some(&s.play.pres.media);
                let mut painter = self.painter.borrow_mut();
                painter.paint(list, bounds.origin, shaper, media, window, cx);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timer_reads_like_a_clock() {
        let t = |s| elapsed(Duration::from_secs(s));
        assert_eq!([t(0), t(75), t(3723)], ["0:00", "1:15", "1:02:03"]);
    }
}
