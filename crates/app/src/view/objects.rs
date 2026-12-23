//! Pictures and shapes on the page: what the mouse does to them, their
//! handles, and what the ribbon does.

use ed_editor::frame::{Handle, handles};
use ed_editor::rich::{Cover, CoverText, DocEditor, Drag, ObjectSort, ObjectState, Order, Side};
use ed_model::doc::DropCap;
use ed_model::doc::{
    CUSTOM_FORM, Color as DocColor, Inline, Place, Placement, Shape, ShapeFill, Stands, ThemeColor,
    Wrap, clean_text, format_date,
};
use ed_model::slides::LineEnds;
use ed_render::{Affine, Color, Item, PathCmd, Point, Rect};
use ed_shapes::{EndKind, LineEnd};
use ed_ui::actions::{
    ObjectAlign, ObjectKind, ObjectOrder, ObjectWrap, WordObjectCommand, WordObjectState,
};
use ed_ui::colors::Paint;
use ed_ui::dialog::{Dialog, Input, Row};
use ed_ui::shape_picker::Pick;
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

pub(super) type Word = DocEditor<AppShaper>;

/// What the mouse holds.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Object,
    Handle(Handle),
    /// Draws a new shape.
    Pen(Pen),
}

#[derive(Clone, Copy)]
struct Press {
    held: Held,
    from: Point,
    now: Point,
    moved: bool,
    /// Ctrl or Shift was down: it selects one more, or one less.
    more: bool,
}

/// What the mouse is doing with objects.
#[derive(Default)]
pub(super) struct Mouse {
    press: Option<Press>,
    /// The handles cut the selected picture.
    cropping: bool,
    /// The next drag draws this shape.
    pen: Option<Pen>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pen {
    TextBox,
    Shape(Pick),
}

#[cfg(test)]
impl Mouse {
    /// Whether the next drag draws or crops.
    pub(super) fn is_busy(&self) -> bool {
        self.pen.is_some() || self.cropping
    }
}

impl Pen {
    fn is_line(self) -> bool {
        matches!(self, Pen::Shape(p) if p.is_line())
    }
}

fn crops(h: Handle) -> bool {
    !matches!(h, Handle::Rotate | Handle::Start | Handle::End)
}

fn grips(s: &ObjectState) -> Vec<(Handle, Point)> {
    let line = s.sort == ObjectSort::Line;
    let mut all = handles(s.frame, s.degrees, s.flip[0], s.flip[1], line);
    if matches!(s.sort, ObjectSort::Chart | ObjectSort::Special) {
        all.retain(|(h, _)| *h != Handle::Rotate);
    }
    all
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
fn new_shape(pick: Pick) -> Shape {
    let accent = |shade| DocColor::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade,
    };
    let line = pick.is_line();
    let [start, end] = pick.arrows.map(|on| LineEnd {
        kind: if on { EndKind::Triangle } else { EndKind::None },
        ..LineEnd::default()
    });
    Shape {
        form: pick.preset.to_string(),
        width: 1_440_000,
        height: if line { 0 } else { 1_080_000 },
        fill: match line {
            true => ShapeFill::None,
            false => ShapeFill::Solid(accent(None)),
        },
        line: Some(ed_model::doc::ShapeLine {
            color: accent((!line).then_some(128)),
            width: 12_700,
            // As thick as the theme says, until it is given a weight.
            themed: Some(2),
            ends: LineEnds { start, end },
            ..Default::default()
        }),
        text_color: Some(DocColor::Theme {
            color: ThemeColor::Light1,
            tint: None,
            shade: None,
        }),
        text_place: Place::Center,
        placement: Some(in_front()),
        ..Shape::default()
    }
}

/// An icon in the line, an inch wide and black until it is given a colour.
pub(crate) fn new_icon(name: &str) -> Option<Shape> {
    let form = ed_slides::form_icon::icon_form(name)?;
    let label = ed_shapes::icon(name)?.label();
    Some(Shape {
        form: CUSTOM_FORM.into(),
        custom: form.custom,
        width: 914_400,
        height: 914_400,
        placement: None,
        fill: ShapeFill::Solid(DocColor::Theme {
            color: ThemeColor::Text1,
            tint: None,
            shade: None,
        }),
        line: None,
        name: format!("Icon: {label}"),
        description: format!("{label} icon"),
        ..Shape::default()
    })
}

/// What is drawn on the page lies on the text, as in Word.
fn in_front() -> Placement {
    Placement {
        wrap: Wrap::Front,
        ..Placement::default()
    }
}

/// The colour of the document for one chosen in the ribbon.
pub(crate) fn doc_color(paint: Paint) -> Option<DocColor> {
    use ThemeColor as T;
    const SLOTS: [ThemeColor; 12] = [
        T::Text1,
        T::Background1,
        T::Text2,
        T::Background2,
        T::Accent1,
        T::Accent2,
        T::Accent3,
        T::Accent4,
        T::Accent5,
        T::Accent6,
        T::Hyperlink,
        T::FollowedHyperlink,
    ];
    // Lighter by 40 percent keeps 60 percent of the colour.
    let part = |percent: u8| {
        let keep = f32::from(100 - percent.min(100)) / 100.0;
        Some((keep * 255.0).round() as u8)
    };
    Some(match paint {
        Paint::Clear => return None,
        Paint::Rgb(c) => DocColor::Rgb(c),
        Paint::Theme { slot, tint } => DocColor::Theme {
            color: *SLOTS.get(usize::from(slot))?,
            tint: if tint > 0 {
                part(tint.unsigned_abs())
            } else {
                None
            },
            shade: if tint < 0 {
                part(tint.unsigned_abs())
            } else {
                None
            },
        },
    })
}

pub(crate) fn paint(color: &DocColor) -> Paint {
    let percent = |keep: u8| 100 - (f32::from(keep) / 2.55).round() as i8;
    match color {
        DocColor::Auto => Paint::Rgb(0),
        DocColor::Rgb(c) => Paint::Rgb(*c),
        DocColor::Mixed { color, white, left } => {
            let part = (100 - left.clamp(&0, &100_000) / 1000) as i8;
            Paint::Theme {
                slot: color.slot() as u8,
                tint: if *white { part } else { -part },
            }
        }
        DocColor::Theme { color, tint, shade } => Paint::Theme {
            slot: color.slot() as u8,
            tint: match (tint, shade) {
                (Some(t), _) => percent(*t),
                (None, Some(s)) => -percent(*s),
                (None, None) => 0,
            },
        },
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
        let mut more = ev.modifiers.control || ev.modifiers.shift;
        more &= !e.chosen_objects().is_empty();
        let held = if let Some(pen) = pen {
            Held::Pen(pen)
        } else if let Some(h) = handle {
            Held::Handle(h)
        } else if let Some(pos) = e.object_here(at).filter(|_| more) {
            e.toggle_object(pos);
            Held::Object
        } else if let Some(pos) = e.object_under(at) {
            if !e.lead_object(pos) || ev.click_count >= 2 {
                e.select_object(pos);
            }
            if ev.click_count >= 2 {
                if self.open_special(window, cx) {
                    // The page would take the keys from the dialog.
                    window.prevent_default();
                    return true;
                }
                let Some(e) = self.word_mut() else {
                    return true;
                };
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
            more,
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
        let picture = matches!(
            e.object_sort(),
            Some(ObjectSort::Picture | ObjectSort::Special)
        );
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
            Held::Pen(pen) => {
                let even = even && !pen.is_line();
                let drawn = p.moved.then(|| between(p.from, p.now, even));
                self.draw_shape(pen, drawn, (p.from, p.now), window, cx);
                return true;
            }
            _ if !p.moved => {
                // A click on one of several leaves only that one selected.
                if p.held == Held::Object
                    && !p.more
                    && let Some(e) = self.word_mut()
                    && let [first, _, ..] = e.chosen_objects()[..]
                {
                    e.select_object(first);
                    self.selection_changed(window, cx);
                }
                return true;
            }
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
        pen: Pen,
        drawn: Option<Rect>,
        (from, to): (Point, Point),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word_edit(window, cx, |e| {
            let Pen::Shape(pick) = pen else {
                let frame = drawn.or(Some(Rect::new(from.x, from.y, 192.0, 72.0)));
                let shape = Shape {
                    placement: Some(in_front()),
                    ..Shape::default()
                };
                e.insert_shape(shape, frame, Some(""));
                return;
            };
            let mut shape = new_shape(pick);
            let frame = drawn.unwrap_or_else(|| {
                let (w, h) = (shape.width as f32 / 9525.0, shape.height as f32 / 9525.0);
                Rect::new(from.x, from.y, w, h)
            });
            if pick.is_line() {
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
            held: Held::Pen(pen),
            from,
            now,
            moved: true,
            ..
        }) = self.objects.press
        {
            let r = between(from, now, false);
            let name = match pen {
                Pen::TextBox => "rect",
                Pen::Shape(p) => p.preset,
            };
            let outlines = ed_shapes::preset(name).map(|g| g.outlines(r, &[]));
            let parts = outlines.into_iter().flatten().filter(|p| p.stroke);
            let outline = parts.map(|p| Item::Path {
                cmds: p.cmds,
                color: SELECT,
                stroke: Some(thin),
            });
            items.push(Item::Rotated {
                center: Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0),
                degrees: 0.0,
                flip_h: pen.is_line() && now.x < from.x,
                flip_v: pen.is_line() && now.y < from.y,
                items: outline.collect(),
            });
            return;
        }
        let others = self.word().map(|e| e.other_frames()).unwrap_or_default();
        items.extend(others.into_iter().map(|(r, degrees)| {
            let c = Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
            Item::Path {
                cmds: frame(r, &Affine::rotation(c, degrees, false, false)),
                color: SELECT,
                stroke: Some(2.0 * thin),
            }
        }));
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
        if self.word().is_none() {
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

    /// Asks for picture files, which go in at the caret.
    pub fn choose_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_pictures(Use::Insert, window, cx);
    }

    /// Puts an icon in at the caret.
    pub fn insert_icon(&mut self, name: &str, cx: &mut Context<Self>) {
        if let (Some(icon), Some(e)) = (new_icon(name), self.word_mut()) {
            e.insert_objects("Insert icon", vec![Inline::Shape(icon)], Vec::new());
            cx.notify();
        }
    }

    fn ask_pictures(&mut self, what: Use, window: &mut Window, cx: &mut Context<Self>) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: what == Use::Insert,
                prompt: Some("Insert".into()),
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Some(paths) = paths.await {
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
        if matches!(command, C::Details | C::AltText | C::Crop | C::Replace)
            && let Some(e) = self.word_mut()
        {
            e.leave_box();
        }
        match command {
            C::Pictures => return cx.emit(crate::wanted::WantPicture),
            C::File => return self.ask_file(window, cx),
            C::Screen => return self.ask_screen(window, cx),
            C::OpenFile => return self.open_file(window, cx),
            C::Signature => return self.ask_signature(window, cx),
            C::Replace => return self.ask_pictures(Use::Replace, window, cx),
            C::TextBox => {
                self.objects.pen = Some(Pen::TextBox);
                return cx.notify();
            }
            C::Draw(pick) => {
                self.objects.pen = Some(Pen::Shape(pick));
                return cx.notify();
            }
            C::Crop => {
                self.objects.cropping = !self.objects.cropping;
                return cx.notify();
            }
            C::Icon(name) => {
                if let Some(icon) = new_icon(name) {
                    self.word_edit(window, cx, |e| {
                        e.insert_objects("Insert icon", vec![Inline::Shape(icon)], Vec::new());
                    });
                }
                return;
            }
            C::Diagram(kind) => {
                self.word_edit(window, cx, |e| {
                    e.insert_diagram(kind);
                });
                return self.show_diagram(true, window, cx);
            }
            C::Cover(i) => return self.cover_page(i, window, cx),
            C::RemoveCover => {
                self.word_edit(window, cx, |e| {
                    e.remove_cover();
                });
                return;
            }
            C::DropCap(how) => {
                self.word_edit(window, cx, |e| {
                    let old = e.drop_cap().unwrap_or(DROP_CAP);
                    e.set_drop_cap(how.map(|in_margin| DropCap { in_margin, ..old }));
                });
                return;
            }
            C::DropCapOptions => return self.ask_drop_cap(window, cx),
            C::FancyText(i) => {
                if let Some(style) = ed_slides::fancy::styles().into_iter().nth(i) {
                    self.word_edit(window, cx, |e| {
                        e.insert_fancy(style.color, style.look);
                    });
                }
                return;
            }
            C::Chart => return self.chart_kinds(true, window, cx),
            C::ChartKind => return self.chart_kinds(false, window, cx),
            C::ChartNumbers => return self.toggle_numbers(window, cx),
            C::ChartParts => return self.chart_parts(window, cx),
            C::DiagramList => return self.toggle_diagram(window, cx),
            C::List => return self.toggle_objects(window, cx),
            C::Details => return self.object_details(window, cx),
            C::AltText => return self.object_words(window, cx),
            _ => {}
        }
        self.word_edit(window, cx, |e| {
            e.on_open_shape(|e| change(e, command));
        });
    }

    pub(super) fn object_state(&self) -> Option<WordObjectState> {
        let e = self.word()?;
        let (sort, object) = match e.open_shape() {
            Some(shape) => (ObjectSort::Shape, shape),
            None => (e.object_sort()?, e.selected_object()?),
        };
        let (fill, line) = match object {
            Inline::Shape(s) => (
                match &s.fill {
                    ShapeFill::Solid(c) => paint(c),
                    _ => Paint::Clear,
                },
                s.line.as_ref(),
            ),
            _ => (Paint::Clear, None),
        };
        let wrap = object.placement().map(|p| p.wrap);
        Some(WordObjectState {
            kind: match sort {
                ObjectSort::Picture => ObjectKind::Picture,
                ObjectSort::Chart => ObjectKind::Chart,
                ObjectSort::Special => match e.selected_stands() {
                    Some((Stands::Signature(_), _)) => ObjectKind::Signature,
                    _ => ObjectKind::File,
                },
                ObjectSort::Shape | ObjectSort::Group => ObjectKind::Shape,
                ObjectSort::TextBox => ObjectKind::TextBox,
                ObjectSort::Line => ObjectKind::Line,
            },
            wrap: wrap.and_then(|w| WRAPS.iter().find(|p| p.1 == w).map(|p| p.0)),
            cropping: self.objects.cropping,
            count: e.chosen_objects().len().max(1),
            group: sort == ObjectSort::Group,
            diagram: e.diagram().is_some(),
            text: matches!(object, Inline::Shape(s) if !s.boxes().is_empty()),
            bend: match object {
                Inline::Shape(Shape { warp: Some(w), .. }) => {
                    ed_shapes::warp_names().find(|n| *n == w.name)
                }
                _ => None,
            },
            fill,
            outline: line.map_or(Paint::Clear, |l| paint(&l.color)),
            weight: line.map_or(0, |l| {
                (e.theme().line_width(l) * 8 / 12_700).clamp(0, 65_535) as u16
            }),
            theme: e.theme().colors,
        })
    }

    fn object_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((w, h)) = self.word().and_then(|e| e.object_size()) else {
            return;
        };
        let turn = match self.word().and_then(|e| e.selected_object()) {
            Some(Inline::Image(i)) => i.rotation,
            Some(Inline::Shape(s)) => s.rotation,
            _ => 0,
        };
        let turn = f64::from(turn) / 60_000.0;
        let turns = self.can_turn();
        let view = cx.entity();
        Dialog::new("Size")
            .rows(
                [
                    Row::new(
                        "Width",
                        Input::length("width", f64::from(w)).range(0.0, 1584.0),
                    ),
                    Row::new(
                        "Height",
                        Input::length("height", f64::from(h)).range(0.0, 1584.0),
                    ),
                    Row::wide(Input::check("ratio", "Keep the proportions", true)),
                ]
                .into_iter()
                .chain(turns.then(|| {
                    Row::new(
                        "Turned by",
                        Input::number("turn", turn).range(-360.0, 360.0).step(15.0),
                    )
                })),
            )
            .on_ok(move |form, window, cx| {
                let new = |id, old: f32| {
                    let v = form.number(id)? as f32;
                    ((v - old).abs() > 0.05).then_some(v)
                };
                let (width, height) = (new("width", w), new("height", h));
                let ratio = form.is_on("ratio");
                let by = form.number("turn").unwrap_or(turn) - turn;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        if width.is_some() || height.is_some() {
                            e.resize_object(width, height, ratio);
                        }
                        if by.abs() >= 0.5 {
                            e.turn_object(by.round() as i32);
                        }
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }

    fn object_words(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = match self.word().and_then(|e| e.selected_object()) {
            Some(Inline::Image(i)) => i.description.clone(),
            Some(Inline::Shape(s)) => s.description.clone(),
            _ => return,
        };
        let view = cx.entity();
        Dialog::new("Alternative Text")
            .rows([
                Row::note(
                    "Say in one or two sentences what is shown. It is read aloud to people who cannot see it.",
                ),
                Row::wide(Input::text("words", words).lines(4)),
            ])
            .on_ok(move |form, window, cx| {
                let words = form.text("words").trim().to_string();
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        e.describe_object(&words);
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }
}

/// As Word makes them.
const DROP_CAP: DropCap = DropCap {
    in_margin: false,
    lines: 3,
    gap: 0,
};

impl DocumentView {
    fn ask_drop_cap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word().filter(|e| e.can_drop_cap()) else {
            return;
        };
        let old = e.drop_cap().unwrap_or(DROP_CAP);
        let view = cx.entity();
        let places = ["In the text", "In the margin"];
        Dialog::new("Drop Cap")
            .rows([
                Row::new(
                    "Position",
                    Input::choice("place", places, usize::from(old.in_margin)),
                ),
                Row::new(
                    "Lines high",
                    Input::number("lines", f64::from(old.lines)).range(1.0, 10.0),
                ),
                Row::new(
                    "Distance from text",
                    Input::length("gap", f64::from(old.gap) / 20.0).range(0.0, 72.0),
                ),
            ])
            .on_ok(move |form, window, cx| {
                let number = |id| form.number(id).unwrap_or(0.0);
                let cap = DropCap {
                    in_margin: form.chosen("place") == Some(1),
                    lines: number("lines").round().clamp(1.0, 10.0) as u8,
                    gap: (number("gap") * 20.0).round() as i32,
                };
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        e.set_drop_cap(Some(cap));
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Asks what a cover page says, and puts it before the text.
    fn cover_page(&mut self, design: u8, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else {
            return;
        };
        let Some(cover) = Cover::ALL.get(usize::from(design)).copied() else {
            return;
        };
        let mut old = e.cover_text();
        if !e.has_cover() {
            let today = e.moment();
            let day = today.split('T').next().unwrap_or_default();
            old.date = format_date(day, "d MMMM yyyy").unwrap_or_default();
        }
        let view = cx.entity();
        Dialog::new("Cover Page")
            .rows([
                Row::new("Title", Input::text("title", old.title)),
                Row::new("Subtitle", Input::text("subtitle", old.subtitle)),
                Row::new("Author", Input::text("author", old.author)),
                Row::new("Company", Input::text("company", old.company)),
                Row::new("Date", Input::text("date", old.date)),
                Row::note(
                    "What is left empty is not on the page. All of it can be changed there later.",
                ),
            ])
            .on_ok(move |form, window, cx| {
                let says = |id| clean_text(form.text(id).trim()).replace('\n', " ");
                let mut text = CoverText {
                    title: says("title"),
                    subtitle: says("subtitle"),
                    author: says("author"),
                    company: says("company"),
                    date: says("date"),
                };
                if text.title.is_empty() {
                    text.title = "Document Title".into();
                }
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        e.set_cover(cover, &text);
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }
}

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
        C::Distribute { across } => e.distribute_objects(across),
        C::Group => e.group_objects(),
        C::Ungroup => e.ungroup_object(),
        C::Turn(degrees) => e.turn_object(degrees),
        C::Flip { across } => e.flip_object(across),
        C::Reset => e.reset_picture(),
        C::EditText => e.edit_shape_text(),
        C::ChangeShape(form) => e.reshape_object(form),
        C::Fill(paint) => e.fill_object(doc_color(paint)),
        C::Outline(paint) => e.outline_object(doc_color(paint)),
        C::Weight(eighths) => e.outline_width(i64::from(eighths) * 12_700 / 8),
        C::Bend(form) => e.bend_object(form),
        C::TextLook(i) => {
            let style = i.and_then(|i| ed_slides::fancy::styles().into_iter().nth(i));
            e.dress_text(style.map(|s| (s.color, s.look)))
        }
        // Done before.
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_ribbon() {
        for p in [
            Paint::Rgb(0x12_34_56),
            Paint::Theme { slot: 4, tint: 0 },
            Paint::Theme { slot: 5, tint: 40 },
            Paint::Theme { slot: 9, tint: -25 },
            Paint::Theme { slot: 1, tint: -5 },
        ] {
            assert_eq!(paint(&doc_color(p).unwrap()), p);
        }
        assert_eq!(doc_color(Paint::Clear), None);
        // Word writes 60 percent lighter as tint 66 in hexadecimal.
        let lighter = doc_color(Paint::Theme { slot: 4, tint: 60 });
        assert!(matches!(
            lighter,
            Some(DocColor::Theme {
                tint: Some(0x66),
                shade: None,
                ..
            })
        ));
    }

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
