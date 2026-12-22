//! Pictures and shapes on the page: what the mouse does to them, their
//! handles, and what the ribbon does.

use ed_editor::frame::{Handle, handles};
use ed_editor::rich::{DocEditor, Drag, ObjectSort, ObjectState, Order, Side};
use ed_model::doc::{Color as DocColor, Inline, Place, Shape, ShapeFill, ThemeColor, Wrap};
use ed_render::{Affine, Color, Item, PathCmd, Point, Rect};
use ed_ui::actions::{
    ObjectAlign, ObjectKind, ObjectOrder, ObjectWrap, WordObjectCommand, WordObjectState,
};
use gpui::{
    ClipboardEntry, ClipboardItem, Context, CursorStyle, ExternalPaths, MouseDownEvent,
    MouseMoveEvent, PathPromptOptions, Window,
};

use super::{AppShaper, DocumentView};

/// Half the size of a handle, and how near the mouse has to be, in pixels
/// of the window.
const HANDLE: f32 = 4.0;
const NEAR: f32 = 7.0;
/// A press that moves less is a click.
const STILL: f32 = 3.0;
const SELECT: Color = Color(0x2B6C_B0FF);
const WHITE: Color = Color(0xFFFF_FFFF);
/// Bytes of one picture file at most.
const LARGEST: u64 = 128 << 20;
const WRAPS: [(ObjectWrap, Wrap); 6] = [
    (ObjectWrap::Square, Wrap::Square),
    (ObjectWrap::Tight, Wrap::Tight),
    (ObjectWrap::Through, Wrap::Through),
    (ObjectWrap::TopAndBottom, Wrap::TopAndBottom),
    (ObjectWrap::Behind, Wrap::Behind),
    (ObjectWrap::Front, Wrap::Front),
];

type Word = DocEditor<AppShaper>;

/// What the mouse holds.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Object,
    Handle(Handle),
    /// Draws a new shape.
    Pen(&'static str),
}

#[derive(Clone, Copy)]
struct Press {
    held: Held,
    from: Point,
    now: Point,
    moved: bool,
}

/// What the mouse is doing with objects.
#[derive(Default)]
pub(super) struct Mouse {
    press: Option<Press>,
    /// The handles cut the selected picture.
    cropping: bool,
    /// The next drag draws this shape.
    pen: Option<&'static str>,
}

impl Mouse {
    pub fn is_down(&self) -> bool {
        self.press.is_some()
    }
}

fn crops(h: Handle) -> bool {
    !matches!(h, Handle::Rotate | Handle::Start | Handle::End)
}

fn grips(s: &ObjectState) -> Vec<(Handle, Point)> {
    let line = s.sort == ObjectSort::Line;
    handles(s.frame, s.degrees, s.flip[0], s.flip[1], line)
}

/// The cursor for a handle of an object turned by `degrees`.
fn cursor(h: Handle, degrees: f32) -> CursorStyle {
    let at = match h {
        Handle::Rotate => return CursorStyle::PointingHand,
        Handle::Start | Handle::End => return CursorStyle::Crosshair,
        Handle::N | Handle::S => 90.0,
        Handle::E | Handle::W => 0.0,
        Handle::NW | Handle::SE => 45.0,
        Handle::NE | Handle::SW => 135.0,
    };
    match (((at + degrees) / 45.0).round() as i32).rem_euclid(4) {
        0 => CursorStyle::ResizeLeftRight,
        1 => CursorStyle::ResizeUpLeftDownRight,
        2 => CursorStyle::ResizeUpDown,
        _ => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn frame(r: Rect, turn: &Affine) -> Vec<PathCmd> {
    let p = |x, y| turn.apply(Point::new(x, y));
    vec![
        PathCmd::MoveTo(p(r.x, r.y)),
        PathCmd::LineTo(p(r.x + r.w, r.y)),
        PathCmd::LineTo(p(r.x + r.w, r.y + r.h)),
        PathCmd::LineTo(p(r.x, r.y + r.h)),
        PathCmd::Close,
    ]
}

fn dot(c: Point, size: f32, round: bool) -> Vec<Item> {
    let r = Rect::new(c.x - size, c.y - size, size * 2.0, size * 2.0);
    let cmds = match round {
        true => ed_render::shape::ellipse(r),
        false => frame(r, &Affine::rotation(c, 0.0, false, false)),
    };
    vec![
        Item::Path {
            cmds: cmds.clone(),
            color: WHITE,
            stroke: None,
        },
        Item::Path {
            cmds,
            color: SELECT,
            stroke: Some(size / HANDLE),
        },
    ]
}

/// The box between two corners; with Shift as high as it is wide.
fn between(a: Point, b: Point, even: bool) -> Rect {
    let (mut w, mut h) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    if even {
        (w, h) = (w.max(h), w.max(h));
    }
    let x = if b.x < a.x { a.x - w } else { a.x };
    let y = if b.y < a.y { a.y - h } else { a.y };
    Rect::new(x, y, w, h)
}

/// A new shape as Word draws it: filled with the first accent colour.
fn new_shape(form: &str) -> Shape {
    let accent = |shade| DocColor::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade,
    };
    let line = form == "line";
    Shape {
        form: form.to_string(),
        width: 1_440_000,
        height: if line { 0 } else { 1_080_000 },
        fill: match line {
            true => ShapeFill::None,
            false => ShapeFill::Solid(accent(None)),
        },
        line: Some(ed_model::doc::ShapeLine {
            color: accent((!line).then_some(128)),
            width: 12_700,
            ..Default::default()
        }),
        text_color: Some(DocColor::Theme {
            color: ThemeColor::Light1,
            tint: None,
            shade: None,
        }),
        text_place: Place::Center,
        ..Shape::default()
    }
}

fn is_picture(path: &std::path::Path) -> bool {
    let ending = path.extension().map(|e| e.to_ascii_lowercase());
    ending.is_some_and(|e| {
        ["png", "jpg", "jpeg", "jfif", "gif", "bmp"]
            .iter()
            .any(|p| e == *p)
    })
}

/// Whether files being dragged are pictures, all of them: they go on the
/// page, and others are opened.
pub(super) fn are_pictures(dragged: &dyn std::any::Any) -> bool {
    let paths = dragged.downcast_ref::<ExternalPaths>();
    paths.is_some_and(|p| !p.paths().is_empty() && p.paths().iter().all(|p| is_picture(p)))
}

/// Pictures that were copied somewhere else.
fn copied_pictures(item: &ClipboardItem) -> Vec<(Vec<u8>, String)> {
    let entries = item.entries().iter();
    let images = entries.filter_map(|e| match e {
        ClipboardEntry::Image(i) => Some((i.bytes.clone(), String::new())),
        _ => None,
    });
    images.collect()
}

impl DocumentView {
    // ---- The mouse ----

    fn handle_at(&self, at: Point) -> Option<(Handle, ObjectState)> {
        let e = self.word()?;
        let s = e.object_state()?;
        let near = NEAR / self.zoom;
        let mut grips = grips(&s);
        if self.objects.cropping {
            grips.retain(|g| crops(g.0));
        }
        // On a small object the corners win.
        let found = grips
            .into_iter()
            .map(|(h, p)| (h, (p.x - at.x).hypot(p.y - at.y)))
            .filter(|g| g.1 <= near)
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((found.0, s))
    }

    /// A press of the mouse; `true` when it was for an object.
    pub(super) fn object_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let at = self.local(ev.position);
        let handle = self.handle_at(at).map(|h| h.0);
        let pen = self.objects.pen.take();
        let Some(e) = self.word_mut() else {
            return false;
        };
        let held = if let Some(form) = pen {
            Held::Pen(form)
        } else if let Some(h) = handle {
            Held::Handle(h)
        } else if let Some(pos) = e.object_under(at) {
            e.select_object(pos);
            if ev.click_count >= 2 {
                // Into a shape to type in it.
                if e.edit_shape_text() {
                    self.changed(window, cx);
                }
                return true;
            }
            Held::Object
        } else {
            self.objects.cropping = false;
            return false;
        };
        self.objects.press = Some(Press {
            held,
            from: at,
            now: at,
            moved: false,
        });
        self.selection_changed(window, cx);
        true
    }

    /// Follows the mouse with what it holds; `true` when it holds an object.
    pub(super) fn object_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let at = self.local(ev.position);
        let (zoom, cropping) = (self.zoom, self.objects.cropping);
        let Some(press) = &mut self.objects.press else {
            return false;
        };
        if ev.pressed_button.is_none() {
            // Let go outside the window.
            self.objects.press = None;
            if let Some(e) = self.word_mut() {
                e.cancel_drag();
            }
            cx.notify();
            return true;
        }
        press.now = at;
        let (dx, dy) = (at.x - press.from.x, at.y - press.from.y);
        let first = !press.moved;
        if first && dx.hypot(dy) * zoom < STILL {
            return true;
        }
        press.moved = true;
        let held = press.held;
        let shift = ev.modifiers.shift;
        cx.notify();
        let Some(e) = self.word_mut() else {
            return true;
        };
        if matches!(held, Held::Pen(_)) || (first && !e.grab_object()) {
            return true;
        }
        // A picture keeps its shape, unless Shift is held; for others it is
        // the other way round.
        let picture = matches!(e.object_sort(), Some(ObjectSort::Picture));
        e.drag_object(match held {
            Held::Handle(Handle::Rotate) => Drag::Rotate {
                to: at,
                snap: shift,
            },
            Held::Handle(handle) if cropping => Drag::Crop { handle, dx, dy },
            Held::Handle(handle) => Drag::Resize {
                handle,
                dx,
                dy,
                keep_ratio: picture != shift,
            },
            // With Shift only straight up, down or sideways.
            _ if shift && dx.abs() >= dy.abs() => Drag::Move { dx, dy: 0.0 },
            _ if shift => Drag::Move { dx: 0.0, dy },
            _ => Drag::Move { dx, dy },
        });
        true
    }

    /// Lets go; `true` when the mouse held an object.
    pub(super) fn object_up(
        &mut self,
        even: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.objects.press.take() else {
            return false;
        };
        let label = match p.held {
            Held::Pen(form) => {
                let drawn = p.moved.then(|| match form {
                    "line" => between(p.from, p.now, false),
                    _ => between(p.from, p.now, even),
                });
                self.draw_shape(form, drawn, (p.from, p.now), window, cx);
                return true;
            }
            _ if !p.moved => return true,
            Held::Object => "Move",
            Held::Handle(Handle::Rotate) => "Rotate",
            Held::Handle(_) if self.objects.cropping => "Crop",
            Held::Handle(_) => "Resize",
        };
        self.word_edit(window, cx, |e| {
            e.drop_object(label);
        });
        true
    }

    fn draw_shape(
        &mut self,
        form: &'static str,
        drawn: Option<Rect>,
        (from, to): (Point, Point),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word_edit(window, cx, |e| {
            if form == TEXT_BOX {
                let frame = drawn.or(Some(Rect::new(from.x, from.y, 192.0, 72.0)));
                e.insert_shape(Shape::default(), frame, Some(""));
                return;
            }
            let mut shape = new_shape(form);
            let frame = drawn.unwrap_or_else(|| {
                let (w, h) = (shape.width as f32 / 9525.0, shape.height as f32 / 9525.0);
                Rect::new(from.x, from.y, w, h)
            });
            if form == "line" {
                shape.flip = [to.x < from.x, to.y < from.y];
            }
            e.insert_shape(shape, Some(frame), None);
        });
    }

    /// The cursor over an object or one of its handles.
    pub(super) fn object_cursor(&mut self, at: Point) -> Option<CursorStyle> {
        if self.objects.pen.is_some() {
            return Some(CursorStyle::Crosshair);
        }
        if let Some((h, s)) = self.handle_at(at) {
            return Some(cursor(h, s.degrees));
        }
        let over = self.word_mut()?.object_under(at).is_some();
        over.then_some(CursorStyle::PointingHand)
    }

    /// Esc: puts the pen or what is dragged down, ends cropping, or goes
    /// from the text of a shape to the shape. `true` if there was one.
    pub(super) fn object_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let held = self.objects.press.take().is_some();
        let pen = self.objects.pen.take().is_some();
        let cropping = std::mem::take(&mut self.objects.cropping);
        let Some(e) = self.word_mut() else {
            return false;
        };
        if held {
            e.cancel_drag();
        }
        let did = held || pen || cropping || e.leave_box();
        if did {
            cx.notify();
        }
        did
    }

    /// The frame and handles of the selected object, and a shape as far as
    /// it is drawn, in the places of the page's display list.
    pub(super) fn object_marks(&self, items: &mut Vec<Item>) {
        let thin = 1.0 / self.zoom;
        if let Some(Press {
            held: Held::Pen(form),
            from,
            now,
            moved: true,
        }) = self.objects.press
        {
            let cmds = match form {
                "line" => vec![PathCmd::MoveTo(from), PathCmd::LineTo(now)],
                _ => frame(
                    between(from, now, false),
                    &Affine::rotation(from, 0.0, false, false),
                ),
            };
            items.push(Item::Path {
                cmds,
                color: SELECT,
                stroke: Some(thin),
            });
            return;
        }
        let Some(s) = self.word().and_then(|e| e.object_state()) else {
            return;
        };
        let f = s.frame;
        let c = Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0);
        let turn = Affine::rotation(c, s.degrees, s.flip[0], s.flip[1]);
        if s.sort != ObjectSort::Line {
            items.push(Item::Path {
                cmds: frame(f, &turn),
                color: SELECT,
                stroke: Some(thin),
            });
        }
        let size = HANDLE / self.zoom;
        for (h, p) in grips(&s) {
            let round = h == Handle::Rotate;
            if self.objects.cropping && !crops(h) {
                continue;
            }
            if round {
                let upright = Affine::rotation(c, s.degrees, false, false);
                items.push(Item::Line {
                    from: upright.apply(Point::new(c.x, f.y)),
                    to: p,
                    width: thin,
                    color: SELECT,
                });
            }
            items.extend(dot(p, size, round || self.objects.cropping));
        }
    }

    // ---- Files ----

    /// Puts copied pictures into the text; `false` when there are none, or
    /// when there is text with them, such as cells of a sheet.
    pub(super) fn paste_pictures(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = |e: &ClipboardEntry| matches!(e, ClipboardEntry::String(_));
        if self.word().is_none() || item.entries().iter().any(text) {
            return false;
        }
        // Files copied in the Explorer.
        for entry in item.entries() {
            if let ClipboardEntry::ExternalPaths(paths) = entry
                && are_pictures(paths)
            {
                self.read_pictures(paths.paths().to_vec(), Use::Insert, window, cx);
                return true;
            }
        }
        let pictures = copied_pictures(item);
        if pictures.is_empty() {
            return false;
        }
        self.word_edit(window, cx, |e| {
            e.insert_pictures(pictures);
        });
        true
    }

    /// Picture files dropped on the page go where they are dropped.
    pub(super) fn drop_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.local(window.mouse_position());
        if let Some(e) = self.word_mut() {
            e.click(at, false);
        }
        self.read_pictures(paths.paths().to_vec(), Use::Insert, window, cx);
    }

    fn ask_pictures(&mut self, what: Use, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: what == Use::Insert,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.read_pictures(paths, what, window, cx);
                });
            }
        })
        .detach();
    }

    /// Reads the files away from the window's thread, then uses them.
    fn read_pictures(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        what: Use,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = cx.background_executor().spawn(async move {
            let one = |path: std::path::PathBuf| {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= LARGEST);
                let bytes = small.then(|| std::fs::read(&path).ok()).flatten();
                (name.unwrap_or_default(), bytes)
            };
            paths.into_iter().map(one).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let files = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut bad = Vec::new();
                let mut good = Vec::new();
                for (name, bytes) in files {
                    match bytes.filter(|b| ed_editor::picture::picture_type(b).is_some()) {
                        Some(b) => good.push((b, name)),
                        None => bad.push(name),
                    }
                }
                this.word_edit(window, cx, |e| match what {
                    Use::Insert => {
                        e.insert_pictures(good);
                    }
                    Use::Replace => {
                        if let Some((bytes, name)) = good.into_iter().next() {
                            e.replace_picture(bytes, &name);
                        }
                    }
                });
                if !bad.is_empty() {
                    let detail = format!(
                        "{}\n\nPNG, JPEG, GIF and BMP files up to 128 MB work.",
                        bad.join("\n")
                    );
                    let _answer = window.prompt(
                        gpui::PromptLevel::Info,
                        "Some files are not pictures that Nexis can place",
                        Some(&detail),
                        &["OK"],
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    // ---- The ribbon ----

    pub(super) fn object_command(
        &mut self,
        command: WordObjectCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use WordObjectCommand as C;
        match command {
            C::Pictures => return self.ask_pictures(Use::Insert, window, cx),
            C::Replace => return self.ask_pictures(Use::Replace, window, cx),
            C::TextBox => {
                self.objects.pen = Some(TEXT_BOX);
                return cx.notify();
            }
            C::Draw(form) => {
                self.objects.pen = Some(form);
                return cx.notify();
            }
            C::Crop => {
                self.objects.cropping = !self.objects.cropping;
                return cx.notify();
            }
            _ => {}
        }
        self.word_edit(window, cx, |e| {
            change(e, command);
        });
    }

    pub(super) fn object_state(&self) -> Option<WordObjectState> {
        let e = self.word()?;
        let sort = e.object_sort()?;
        let object = e.selected_object()?;
        let (fill, line) = match object {
            Inline::Shape(s) => (
                match &s.fill {
                    ShapeFill::Solid(c) => Some(e.theme().color_rgb(c)),
                    _ => None,
                },
                s.line.as_ref(),
            ),
            _ => (None, None),
        };
        let wrap = object.placement().map(|p| p.wrap);
        Some(WordObjectState {
            kind: match sort {
                ObjectSort::Picture => ObjectKind::Picture,
                ObjectSort::Chart => ObjectKind::Chart,
                ObjectSort::Shape => ObjectKind::Shape,
                ObjectSort::TextBox => ObjectKind::TextBox,
                ObjectSort::Line => ObjectKind::Line,
            },
            wrap: wrap.and_then(|w| WRAPS.iter().find(|p| p.1 == w).map(|p| p.0)),
            cropping: self.objects.cropping,
            fill,
            outline: line.map(|l| e.theme().color_rgb(&l.color)),
            weight: line.map_or(0, |l| (l.width * 8 / 12_700).clamp(0, 65_535) as u16),
            theme: e.theme().colors,
        })
    }
}

/// The pen for a text box: no name of a shape.
const TEXT_BOX: &str = "";

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Insert,
    Replace,
}

/// Commands that change the document at once.
fn change(e: &mut Word, command: WordObjectCommand) -> bool {
    use WordObjectCommand as C;
    match command {
        C::Wrap(to) => {
            let to = to.and_then(|w| WRAPS.iter().find(|p| p.0 == w).map(|p| p.1));
            e.set_wrap(to)
        }
        C::Position(x, y) => {
            let across = [Side::Left, Side::Center, Side::Right];
            let down = [Side::Top, Side::Middle, Side::Bottom];
            let i = |n: u8| usize::from(n.min(2));
            e.position_object(across[i(x)], down[i(y)])
        }
        C::Order(order) => e.order_object(match order {
            ObjectOrder::Forward => Order::Forward,
            ObjectOrder::ToFront => Order::ToFront,
            ObjectOrder::Backward => Order::Backward,
            ObjectOrder::ToBack => Order::ToBack,
        }),
        C::Align(side) => e.align_object(match side {
            ObjectAlign::Left => Side::Left,
            ObjectAlign::Center => Side::Center,
            ObjectAlign::Right => Side::Right,
            ObjectAlign::Top => Side::Top,
            ObjectAlign::Middle => Side::Middle,
            ObjectAlign::Bottom => Side::Bottom,
        }),
        C::Turn(degrees) => e.turn_object(degrees),
        C::Flip { across } => e.flip_object(across),
        C::Reset => e.reset_picture(),
        C::EditText => e.edit_shape_text(),
        C::ChangeShape(form) => e.reshape_object(form),
        C::Fill(paint) => e.fill_object(paint.map(DocColor::Rgb)),
        C::Outline(paint) => e.outline_object(paint.map(DocColor::Rgb)),
        C::Weight(eighths) => e.outline_width(i64::from(eighths) * 12_700 / 8),
        // Done before.
        C::Pictures | C::Replace | C::TextBox | C::Draw(_) | C::Crop | C::Details | C::AltText => {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_drawn_from_any_corner() {
        let (a, b) = (Point::new(50.0, 40.0), Point::new(20.0, 100.0));
        assert_eq!(between(a, b, false), Rect::new(20.0, 40.0, 30.0, 60.0));
        assert_eq!(between(a, b, true), Rect::new(-10.0, 40.0, 60.0, 60.0));
    }

    #[test]
    fn cursors_turn_with_the_object() {
        assert_eq!(cursor(Handle::N, 0.0), CursorStyle::ResizeUpDown);
        assert_eq!(cursor(Handle::N, 90.0), CursorStyle::ResizeLeftRight);
        assert_eq!(cursor(Handle::SE, 0.0), CursorStyle::ResizeUpLeftDownRight);
    }

    #[test]
    fn only_pictures_are_dropped_on_the_page() {
        assert!(is_picture(std::path::Path::new("C:/फोटो.JPG")));
        assert!(!is_picture(std::path::Path::new("C:/report.docx")));
    }
}
