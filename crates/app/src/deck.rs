//! The presentation page: slide thumbnails on the left, the current slide
//! fitted in the middle on a grey background. One element paints both from
//! the slide editor's display lists, with the selection, handles and caret
//! on top.
//!
//! Mouse: thumbnails select and drag to reorder; on the slide a click
//! places the caret in text or selects a shape, Shift or Ctrl adds to the
//! selection, a drag moves (snapping to guides), handles resize (Shift
//! keeps proportions) and turn, and a drag on empty space selects what it
//! covers. Keys depend on what is selected: text takes typing and caret
//! keys, shapes are nudged and deleted, and otherwise the arrows change
//! slides.

use std::ops::Range;

use ed_editor::Motion;
use ed_model::doc::{Align, Emu};
use ed_model::slide_ops::{AlignShapes, Axis};
use ed_model::slides::{
    Animation, CommentId, Crop, FillDetail, GradientShape, Presentation, ShapeId, ShapeKind,
    SlideError, SlideId, Spacing, TextLoc, Transform,
};
use ed_model::suggest::Proposed;
use ed_render::{Affine, Color, DisplayList, Item, PathCmd, Point, Rect, Scale};
use ed_slides::editor::AcceptError;
use ed_slides::{
    BoxKind, EMU_PER_PX, Format, Handle, NewShape, SlideEditor,
    painter::crop_to,
    px,
    shapes::{handles, resize, rotation_towards, snap},
};
use ed_text::Shaper;
use ed_ui::actions::{Bold, Copy, Cut, Italic, Paste, PasteText, Redo, Undo};
use ed_ui::{EditState, FormatCommand, FormatState, ParaAlign, SlideCommand};
use gpui::{
    App, Bounds, ContentMask, Context, Div, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent,
    Style, UTF16Selection, Window, actions, div, point, prelude::*, px as gpx, relative, size,
};

use crate::paint::Painter;
use crate::view::{AppShaper, next_size};

mod actions;
mod bar;
mod carry;
pub(crate) mod chart;
mod chart_tab;
mod clip;
mod compare;
mod design;
pub(crate) mod diagram;
mod effect_marks;
mod effects;
pub(crate) mod fancy;
mod form;
mod format;
mod format_tones;
mod home;
mod insert;
mod master;
mod media_album;
mod object;
mod object_shape;
mod object_table;
mod outline;
mod outline_page;
mod outside;
mod panes;
mod preview;
mod proposals;
pub use proposals::{DeckCard, DeckWaiting};
mod reuse;
mod review;
mod sections;
mod select;
mod show_setup;
mod sorter;
#[cfg(test)]
mod speed_tests;
mod spelling;
mod spelling_menu;
mod spelling_pane;
mod thesaurus;
mod tools;
mod zoom;

use bar::{Bar, BarKind};
pub use carry::LeaveSlide;
use chart::Charts;
use insert::Insert;
use master::Masters;
pub use media_album::MakeAlbum;
use panes::Notes;
use preview::Preview;
pub use reuse::TakeSlides;
use review::Review;
use sections::Sections;
use sorter::Sorter;
use tools::{Guide, PictureFor};

pub const CONTEXT: &str = "Slides";
/// Around the slide and the panes beside it.
const PAGE: &str = "SlidesPage";

/// Width of the thumbnail strip.
const STRIP: f32 = 210.0;
/// Room for slide numbers left of the thumbnails.
const NUMBERS: f32 = 34.0;
const THUMB_GAP: f32 = 14.0;
const STRIP_TOP: f32 = 12.0;
/// Grey space around the slide.
const MARGIN: f32 = 28.0;
const ACCENT: Color = Color(0xC43E1CFF);
const SELECT: Color = Color(0x7F7F7FFF);
const HANDLE_FILL: Color = Color(0xFFFFFFFF);
const GUIDE: Color = Color(0xE0592AFF);
const GHOST: Color = Color(0x5B9BD5FF);
/// A drag starts after the mouse moves this far, window pixels.
const DRAG_START: f32 = 4.0;
/// Wheel travel that moves one slide on, over the slide.
const WHEEL_STEP: f32 = 60.0;
/// Half the size of a handle, window pixels.
const HANDLE: f32 = 4.5;
/// Arrow keys move shapes this far, Ctrl+arrow a fine step (EMU).
const NUDGE: Emu = 76_200;
const FINE_NUDGE: Emu = 12_700;

/// Draws the pictures of the galleries in the background, so that they open
/// at once.
pub(crate) fn draw_pictures() {
    preview::draw_pictures();
    effects::draw_pictures();
}

/// The colors around the slides, light or dark.
fn themed(color: u32) -> Color {
    Color(u32::from(ed_ui::theme::rgb(color)))
}
fn canvas_color() -> Color {
    themed(ed_ui::theme::CANVAS)
}
fn edge_color() -> Color {
    themed(ed_ui::theme::BORDER)
}
/// The numbers and names in the list of slides.
fn number_color() -> Color {
    themed(ed_ui::theme::TEXT)
}

macro_rules! motions {
    ($($move:ident $select:ident $key:literal $motion:ident;)*) => {
        actions!(slides, [$($move, $select,)*]);

        fn motion_bindings() -> Vec<KeyBinding> {
            vec![$(
                KeyBinding::new($key, $move, Some(CONTEXT)),
                KeyBinding::new(concat!("shift-", $key), $select, Some(CONTEXT)),
            )*]
        }

        fn on_motions(div: Div, cx: &mut Context<SlidesView>) -> Div {
            div $(
                .on_action(cx.listener(|v, _: &$move, w, cx| v.motion(Motion::$motion, false, w, cx)))
                .on_action(cx.listener(|v, _: &$select, w, cx| v.motion(Motion::$motion, true, w, cx)))
            )*
        }
    };
}

motions! {
    MoveLeft SelectLeft "left" Left;
    MoveRight SelectRight "right" Right;
    MoveUp SelectUp "up" Up;
    MoveDown SelectDown "down" Down;
    MoveWordLeft SelectWordLeft "ctrl-left" WordLeft;
    MoveWordRight SelectWordRight "ctrl-right" WordRight;
    MoveLineStart SelectLineStart "home" LineStart;
    MoveLineEnd SelectLineEnd "end" LineEnd;
    MoveDocStart SelectDocStart "ctrl-home" DocStart;
    MoveDocEnd SelectDocEnd "ctrl-end" DocEnd;
}

actions!(
    slides,
    [
        PrevSlide,
        NextSlide,
        Backspace,
        Delete,
        Newline,
        LineBreak,
        Tab,
        BackTab,
        SelectAll,
        Escape,
        Underline,
        AlignLeft,
        AlignCenter,
        AlignRight,
        Justify,
        Grow,
        Shrink,
        NewSlideKey,
        DuplicateKey,
        ShowFromStart,
        ShowFromCurrent,
        GroupKey,
        UngroupKey,
        FindKey,
        ReplaceKey,
        FindAgain,
        FindBefore,
        LinkKey,
        CopyFormat,
        PasteFormat
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mut v = motion_bindings();
    v.extend([
        KeyBinding::new("pageup", PrevSlide, c),
        KeyBinding::new("pagedown", NextSlide, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("shift-enter", LineBreak, c),
        KeyBinding::new("tab", Tab, c),
        KeyBinding::new("shift-tab", BackTab, c),
        KeyBinding::new("ctrl-a", SelectAll, c),
        KeyBinding::new("escape", Escape, c),
        KeyBinding::new("ctrl-b", Bold, c),
        KeyBinding::new("ctrl-i", Italic, c),
        KeyBinding::new("ctrl-u", Underline, c),
        KeyBinding::new("ctrl-l", AlignLeft, c),
        KeyBinding::new("ctrl-e", AlignCenter, c),
        KeyBinding::new("ctrl-r", AlignRight, c),
        KeyBinding::new("ctrl-j", Justify, c),
        KeyBinding::new("ctrl-shift-.", Grow, c),
        KeyBinding::new("ctrl-shift-,", Shrink, c),
        KeyBinding::new("ctrl-c", Copy, c),
        KeyBinding::new("ctrl-insert", Copy, c),
        KeyBinding::new("ctrl-x", Cut, c),
        KeyBinding::new("shift-delete", Cut, c),
        KeyBinding::new("ctrl-v", Paste, c),
        KeyBinding::new("shift-insert", Paste, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
        KeyBinding::new("ctrl-m", NewSlideKey, c),
        KeyBinding::new("ctrl-d", DuplicateKey, c),
        KeyBinding::new("ctrl-g", GroupKey, c),
        KeyBinding::new("ctrl-shift-g", UngroupKey, c),
        KeyBinding::new("ctrl-shift-c", CopyFormat, c),
        KeyBinding::new("ctrl-alt-c", CopyFormat, c),
        KeyBinding::new("ctrl-alt-v", PasteFormat, c),
        KeyBinding::new("ctrl-shift-v", PasteText, c),
    ]);
    let c = Some(PAGE);
    v.extend([
        KeyBinding::new("f5", ShowFromStart, c),
        KeyBinding::new("shift-f5", ShowFromCurrent, c),
        KeyBinding::new("ctrl-f", FindKey, c),
        KeyBinding::new("ctrl-h", ReplaceKey, c),
        KeyBinding::new("ctrl-k", LinkKey, c),
        KeyBinding::new("f3", FindAgain, c),
        KeyBinding::new("shift-f3", FindBefore, c),
    ]);
    v.extend(bar::key_bindings());
    v.extend(chart::key_bindings());
    v.extend(insert::key_bindings());
    v.extend(review::key_bindings());
    v.extend(panes::key_bindings());
    v.extend(diagram::key_bindings());
    v.extend(zoom::key_bindings());
    v.extend(home::key_bindings());
    v.extend(thesaurus::key_bindings());
    v.extend(outline::key_bindings());
    v.extend(spelling::key_bindings());
    v.extend(proposals::key_bindings());
    v
}

/// Where things are in the element, from its top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub width: f32,
    pub height: f32,
    /// Window pixels per slide pixel in the strip.
    pub thumb_scale: f32,
    pub thumb_h: f32,
    /// The current slide.
    pub slide: Rect,
    /// Window pixels per slide pixel on the canvas.
    pub scale: f32,
    /// What is seen of the slide and around it, without the rulers.
    pub canvas: Rect,
    /// How wide the list of slides is.
    pub strip: f32,
    /// The page of the Notes Page view.
    pub sheet: Option<Rect>,
}

impl Geometry {
    pub fn new(width: f32, height: f32, slide_w: f32, slide_h: f32) -> Geometry {
        let thumb_w = STRIP - NUMBERS - 16.0;
        let thumb_scale = thumb_w / slide_w.max(1.0);
        let (cw, ch) = (
            (width - STRIP - 2.0 * MARGIN).max(10.0),
            (height - 2.0 * MARGIN).max(10.0),
        );
        let scale = (cw / slide_w.max(1.0)).min(ch / slide_h.max(1.0));
        let (w, h) = (slide_w * scale, slide_h * scale);
        Geometry {
            width,
            height,
            thumb_scale,
            thumb_h: slide_h * thumb_scale,
            slide: Rect::new(
                STRIP + ((width - STRIP) - w) / 2.0,
                (height - h) / 2.0,
                w,
                h,
            ),
            scale,
            canvas: Rect::new(STRIP, 0.0, (width - STRIP).max(10.0), height.max(10.0)),
            strip: STRIP,
            sheet: None,
        }
    }

    fn stride(&self) -> f32 {
        self.thumb_h + THUMB_GAP
    }

    /// Thumbnail `i`, with the strip scrolled by `scroll`.
    pub fn thumb(&self, i: usize, scroll: f32) -> Rect {
        Rect::new(
            NUMBERS,
            STRIP_TOP + i as f32 * self.stride() - scroll,
            STRIP - NUMBERS - 16.0,
            self.thumb_h,
        )
    }

    /// From element pixels to slide pixels.
    pub fn to_slide(self, p: Point) -> Point {
        Point::new(
            (p.x - self.slide.x) / self.scale,
            (p.y - self.slide.y) / self.scale,
        )
    }

    /// From slide pixels to element pixels.
    pub fn to_element(self) -> Scale {
        Scale {
            s: self.scale,
            dx: self.slide.x,
            dy: self.slide.y,
        }
    }
}

/// The index a slide dragged from `from` to gap `gap` ends at.
pub fn drop_index(from: usize, gap: usize) -> usize {
    if gap > from { gap - 1 } else { gap }
}

/// What a press of the mouse button is doing.
#[derive(Clone, Debug)]
enum Press {
    Thumb {
        from: usize,
        y: f32,
        dragging: bool,
        gap: usize,
    },
    /// Selecting text.
    Text(TextLoc),
    /// The same in the outline.
    Outline,
    /// Moving the selected shapes, slide pixels.
    Move {
        start: Point,
        moving: bool,
        dx: f32,
        dy: f32,
        guides: Vec<(Point, Point)>,
    },
    Resize {
        id: ShapeId,
        handle: Handle,
        start: Point,
        from: Transform,
        now: Transform,
    },
    Rotate {
        id: ShapeId,
        from: Transform,
        now: Transform,
    },
    Crop {
        id: ShapeId,
        handle: Handle,
        start: Point,
        from: (Transform, Crop),
        now: (Transform, Crop),
    },
    Guide(usize),
    /// The thumb of a scroll bar, and where on it the mouse is.
    Bar {
        along: bool,
        grip: f32,
    },
    /// On the mark of a comment, dragged by so many window pixels.
    Comment {
        id: CommentId,
        start: Point,
        dx: f32,
        dy: f32,
    },
    /// Dragging a yellow handle.
    Form {
        id: ShapeId,
        handle: usize,
    },
    /// Drawing a new shape.
    Insert {
        kind: NewShape,
        start: Point,
        now: Point,
    },
    /// Selecting the shapes a rectangle covers.
    Band {
        start: Point,
        now: Point,
    },
}

pub struct SlidesView {
    focus: FocusHandle,
    /// Of the presentation, or of its masters while those are shown.
    editor: SlideEditor<AppShaper>,
    /// While the Slide Master view is open.
    masters: Option<Masters>,
    /// The notes are shown only while the Notes Page view is.
    notes_for_page: bool,
    /// The outline, while it is shown instead of small slides.
    outline: Option<outline::OutlineList>,
    painter: Painter,
    /// Top left of the element in the window.
    origin: gpui::Point<Pixels>,
    geometry: Option<Geometry>,
    zoom: zoom::Zoom,
    /// The same as `show`, in a window.
    reading: Option<usize>,
    strip_scroll: f32,
    wheel: f32,
    press: Option<Press>,
    /// The current slide when the strip last followed it.
    followed: Option<usize>,
    /// The next press on the slide draws this shape.
    inserting: Option<NewShape>,
    /// The shape inside a selected group that was pressed: selected on its
    /// own if the button comes up without a drag.
    enter: Option<ShapeId>,
    /// The last click was in the thumbnail strip: Delete removes slides.
    strip_active: bool,
    clips: outside::Clips,
    /// Another one for each presentation that was in this view.
    pres_number: u64,
    /// Asks the window to begin this slide show.
    show: Option<crate::show::Start>,
    bar: Option<Bar>,
    notes: Option<Notes>,
    sorter: Option<Sorter>,
    animation_pane: bool,
    /// Whether the slide show opens the presenter view.
    presenter: bool,
    grid: bool,
    show_guides: bool,
    guides: Vec<Guide>,
    /// The handles of the selected picture crop it.
    cropping: bool,
    /// The format the next click puts on what it hits.
    painting: Option<Format>,
    /// The last format copied with its key.
    kept_format: Option<Format>,
    charts: Charts,
    chart_known: chart_tab::Known,
    played: clip::Played,
    insert: Insert,
    dialog_focus: FocusHandle,
    review: Review,
    sections: Sections,
    spelling: spelling::Spelling,
    /// A transition shown on the slide.
    preview: Option<Preview>,
    /// The slide's effects, playing on it.
    playing: Option<effects::Playing>,
    /// Effects the next shape clicked gets.
    effects_taken: Option<Vec<Animation>>,
    /// How often the ribbon was sent to the tab of an object.
    object_opened: u64,
    table_pen: object_table::Pen,
    synonyms: gpui::WeakEntity<crate::view::spell_synonyms::ThesaurusPane>,
    table_gallery: object_table::Gallery,
    /// What waits to be accepted, in a second editor.
    proposed: Option<Box<proposals::Proposals>>,
    /// The same while the slides are drawn from that one.
    lent: Option<Box<proposals::Proposals>>,
}

fn new_shape(s: ed_ui::NewShape) -> NewShape {
    match s {
        ed_ui::NewShape::TextBox => NewShape::TextBox,
        ed_ui::NewShape::Rect => NewShape::Rect,
        ed_ui::NewShape::RoundRect => NewShape::RoundRect,
        ed_ui::NewShape::Ellipse => NewShape::Ellipse,
        ed_ui::NewShape::Line => NewShape::Line,
    }
}

/// English Metric Units per point.
const EMU_PER_POINT: f32 = 12_700.0;

/// A gradient from top to bottom.
fn down(from: u32, to: u32) -> FillDetail {
    use ed_model::doc::Color::Rgb;
    let angle = 90 * 60_000;
    FillDetail::gradient(Rgb(from), Rgb(to), GradientShape::Linear { angle })
}

fn shape_align(a: ed_ui::actions::ShapeAlign) -> AlignShapes {
    use ed_ui::actions::ShapeAlign as A;
    match a {
        A::Left => AlignShapes::Left,
        A::Center => AlignShapes::Center,
        A::Right => AlignShapes::Right,
        A::Top => AlignShapes::Top,
        A::Middle => AlignShapes::Middle,
        A::Bottom => AlignShapes::Bottom,
    }
}

fn emu(v: f32) -> Emu {
    (v * EMU_PER_PX).round() as Emu
}

impl SlidesView {
    pub fn new(shaper: AppShaper, pres: Presentation, cx: &mut Context<Self>) -> Self {
        insert::set_clock();
        cx.observe_global::<crate::view::spell_words::Speller>(|_, cx| cx.notify())
            .detach();
        SlidesView {
            focus: cx.focus_handle(),
            editor: SlideEditor::new(shaper, pres),
            masters: None,
            notes_for_page: false,
            outline: None,
            painter: Painter::new(crate::options::GlyphMode::Atlas),
            origin: point(gpx(0.0), gpx(0.0)),
            geometry: None,
            zoom: zoom::Zoom::default(),
            reading: None,
            strip_scroll: 0.0,
            wheel: 0.0,
            press: None,
            followed: None,
            inserting: None,
            enter: None,
            strip_active: false,
            clips: outside::Clips::default(),
            pres_number: 0,
            show: None,
            bar: None,
            notes: None,
            sorter: None,
            animation_pane: false,
            presenter: true,
            grid: false,
            show_guides: false,
            guides: Vec::new(),
            cropping: false,
            painting: None,
            kept_format: None,
            charts: Charts::default(),
            chart_known: Default::default(),
            played: Default::default(),
            insert: Insert::default(),
            dialog_focus: cx.focus_handle(),
            review: Review::default(),
            sections: Sections::default(),
            spelling: spelling::Spelling::default(),
            preview: None,
            playing: None,
            effects_taken: None,
            object_opened: 0,
            table_pen: Default::default(),
            synonyms: gpui::WeakEntity::new_invalid(),
            table_gallery: Default::default(),
            proposed: None,
            lent: None,
        }
    }

    /// The editor of the presentation.
    /// Pictures that suggestions about to be shown need. It is no edit.
    pub fn bring_media(&mut self, media: std::collections::BTreeMap<String, ed_model::doc::Media>) {
        self.editor.bring_media(media);
    }

    pub fn editor(&self) -> &SlideEditor<AppShaper> {
        match &self.masters {
            Some(m) => &m.view.real,
            None => &self.editor,
        }
    }

    pub fn editor_mut(&mut self) -> &mut SlideEditor<AppShaper> {
        match &mut self.masters {
            Some(m) => &mut m.view.real,
            None => &mut self.editor,
        }
    }

    /// Puts another presentation in the view, with an empty history.
    pub fn set_presentation(&mut self, pres: Presentation, cx: &mut Context<Self>) {
        insert::set_clock();
        self.pres_number += 1;
        self.close_masters(cx);
        self.insert.close();
        self.charts = Charts::default();
        self.review.reset();
        self.forget_ignored();
        self.editor.set_presentation(pres);
        self.proposed = None;
        self.strip_scroll = 0.0;
        self.zoom = zoom::Zoom {
            ruler: self.zoom.ruler,
            wide: self.zoom.wide,
            page: self.zoom.page,
            ..zoom::Zoom::default()
        };
        self.followed = None;
        self.press = None;
        self.inserting = None;
        self.bar = None;
        self.sorter = None;
        self.guides.clear();
        self.show_guides = false;
        self.cropping = false;
        self.painting = None;
        self.reset_notes();
        self.sync_notes(cx);
        cx.notify();
    }

    /// Applies suggested operations as one undo step, or says in plain
    /// words why the presentation was left as it is.
    pub fn accept_proposed(
        &mut self,
        label: &str,
        ops: &[&Proposed<Presentation>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.close_masters(cx);
        let result = self.editor.accept_proposed(label, ops);
        self.changed(window, cx);
        result.map_err(|e| match e {
            AcceptError::Conflict(_) => {
                "Not accepted: the slides changed since this was suggested.".to_owned()
            }
            AcceptError::Failed(e) => format!("Not accepted: {e}."),
        })
    }

    /// Shows a slide. Returns false when there is none with this id.
    pub fn show_slide(&mut self, id: SlideId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.close_masters(cx);
        let Some(index) = self.editor.presentation().slide_index(id) else {
            return false;
        };
        self.editor.go_to(index);
        self.changed(window, cx);
        true
    }

    /// A slide show the view asked for, starting at this slide.
    /// The slide from which the reading view was asked for.
    pub fn take_reading(&mut self) -> Option<usize> {
        self.reading.take()
    }

    pub fn take_show(&mut self) -> Option<crate::show::Start> {
        let show = self.show.take()?;
        self.stop_clip();
        Some(show)
    }

    pub fn edit_state(&self) -> EditState {
        let v = self.editor.view();
        EditState {
            can_undo: self.editor().can_undo(),
            can_redo: self.editor().can_redo(),
            has_selection: !v.shapes.is_empty() || v.text.is_some_and(|(a, h)| a != h),
            words: None,
        }
    }

    /// Formatting at the caret or of the selected shapes, for the ribbon.
    pub fn format_state(&self) -> FormatState {
        let t = self.editor.text_state();
        FormatState {
            bold: t.bold,
            italic: t.italic,
            underline: t.underline,
            strike: t.strike,
            align: match t.align {
                Some(Align::Center) => ParaAlign::Center,
                Some(Align::Right) => ParaAlign::Right,
                Some(Align::Justify | Align::Distribute) => ParaAlign::Justify,
                _ => ParaAlign::Left,
            },
            style: None,
            bullets: t.bullets,
            numbers: t.numbers,
            size: t.size,
            font: t.font,
            color: t.color,
        }
    }

    pub fn status(&self) -> String {
        match &self.masters {
            Some(m) => m.view.status(&self.editor),
            None => self
                .proposed_status()
                .unwrap_or_else(|| self.editor.status()),
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cropping && self.editor.selected_picture().is_none() {
            self.cropping = false;
        }
        self.sync_masters();
        self.sync_notes(cx);
        self.sync_numbers();
        self.recheck(cx);
        self.zoom.reveal = true;
        self.reveal_outline();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn report(&mut self, r: Result<(), SlideError>, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = r {
            eprintln!("slide edit failed: {e}");
        }
        self.changed(window, cx);
    }

    /// Carries out a command of the presentation ribbon.
    pub fn command(&mut self, command: SlideCommand, window: &mut Window, cx: &mut Context<Self>) {
        if let SlideCommand::Chart(c) = command {
            return self.chart_command(c, window, cx);
        }
        if let SlideCommand::View(c) = command {
            return self.view_command(c, window, cx);
        }
        if self.master_takes(&command, window, cx) {
            return;
        }
        window.focus(&self.focus, cx);
        let e = &mut self.editor;
        let r = match command {
            SlideCommand::Chart(_) | SlideCommand::View(_) => return,
            SlideCommand::NewSlide(i) => match e.layouts().get(i) {
                Some((layout, _)) => e.add_slide(*layout),
                None => Ok(()),
            },
            SlideCommand::Duplicate => e.duplicate_slide(),
            SlideCommand::Delete => e.delete_slide(),
            SlideCommand::Hide => e.toggle_hidden(),
            SlideCommand::Insert(s) => {
                self.inserting = Some(new_shape(s));
                e.select_shapes(Vec::new());
                Ok(())
            }
            SlideCommand::Picture => {
                cx.emit(crate::wanted::WantPicture);
                Ok(())
            }
            SlideCommand::FillPicture => {
                self.pick_picture(PictureFor::Fill, window, cx);
                Ok(())
            }
            SlideCommand::BackgroundPicture { all } => {
                self.pick_picture(PictureFor::Background { all }, window, cx);
                Ok(())
            }
            SlideCommand::Transition(t) => self.choose_transition(t),
            SlideCommand::TransitionTime(ms) => self.change_transition(|t| t.duration = ms),
            SlideCommand::AdvanceOnClick(on) => self.change_transition(|t| t.on_click = on),
            SlideCommand::AdvanceAfter(ms) => self.change_transition(|t| t.after = ms),
            SlideCommand::TransitionToAll => self.transition_to_all(),
            SlideCommand::InsertTable { rows, columns } => {
                let r = e.insert_table(rows, columns).map(|_| ());
                self.open_object_tab();
                r
            }
            SlideCommand::Table(t) => e.edit_table(tools::table_edit(t)),
            SlideCommand::Place(c) => return self.insert_command(c, window, cx),
            SlideCommand::Review(c) => return self.review_command(c, window, cx),
            SlideCommand::Page(c) => return self.page_command(c, window, cx),
            SlideCommand::Home(c) => return self.home_command(c, window, cx),
            SlideCommand::Shape(c) => return self.shape_command(c, window, cx),
            SlideCommand::Cells(c) => return self.table_command(c, window, cx),
            SlideCommand::EditLink => {
                self.open_bar(BarKind::Link, window, cx);
                return;
            }
            SlideCommand::Find => {
                self.open_bar(BarKind::Find, window, cx);
                return;
            }
            SlideCommand::Replace => {
                self.open_bar(BarKind::Replace, window, cx);
                return;
            }
            SlideCommand::ToggleNotes => {
                self.toggle_notes(window, cx);
                cx.notify();
                return;
            }
            SlideCommand::ToggleSorter => {
                self.toggle_sorter();
                Ok(())
            }
            SlideCommand::TogglePresenter => {
                self.presenter = !self.presenter;
                Ok(())
            }
            SlideCommand::ToggleGrid => {
                self.grid = !self.grid;
                Ok(())
            }
            SlideCommand::ToggleGuides => {
                self.toggle_guides();
                Ok(())
            }
            SlideCommand::ToggleCrop => {
                self.toggle_crop();
                Ok(())
            }
            SlideCommand::FormatPainter => {
                self.toggle_painter();
                Ok(())
            }
            SlideCommand::Animate { effect, exit } => self.animate(effect, exit),
            SlideCommand::AnimationStart(start) => self.animation_start(start),
            SlideCommand::AnimationTime(ms) => self.animation_time(ms),
            SlideCommand::RemoveAnimation => e.remove_animations(),
            SlideCommand::ToggleAnimationPane => {
                self.animation_pane = !self.animation_pane;
                Ok(())
            }
            SlideCommand::BringToFront => e.restack(true),
            SlideCommand::SendToBack => e.restack(false),
            SlideCommand::Fill(c) => e.set_fill(c),
            SlideCommand::Outline(c) => e.set_outline(c),
            SlideCommand::Gradient(from, to) => e.fill_with(down(from, to)),
            SlideCommand::OutlineWidth(pt) => {
                e.set_outline_width((pt * EMU_PER_POINT).round() as Emu)
            }
            SlideCommand::OutlineDash(name) => e.set_outline_dash(name),
            SlideCommand::Shadow(on) => e.set_shadow(on.then(Default::default)),
            SlideCommand::Group if !e.can_group() => Ok(()),
            SlideCommand::Group => e.group(),
            SlideCommand::Ungroup => e.ungroup(),
            SlideCommand::AlignShapes(a) => e.align_selected(shape_align(a)),
            SlideCommand::Distribute { .. } if e.selected_shapes().len() < 2 => Ok(()),
            SlideCommand::Distribute { across } => e.distribute_selected(if across {
                Axis::Horizontal
            } else {
                Axis::Vertical
            }),
            SlideCommand::Background { color, all } => {
                e.set_background(color.map(ed_model::doc::Color::Rgb), all)
            }
            SlideCommand::BackgroundGradient { from, to, all } => {
                e.fill_background(down(from, to), all)
            }
            SlideCommand::Design(d) => self.design(d, window, cx),
            SlideCommand::Change(c) => self.slide_change(c, window, cx),
            SlideCommand::Clip(c) => self.clip_command(c, window, cx),
            SlideCommand::Effect(c) => self.slide_effect(c, window, cx),
            SlideCommand::Theme(i) => e.set_built_in(i),
            SlideCommand::ThemeColors(i) => e.set_color_theme(i),
            SlideCommand::ThemeFonts(i) => e.set_font_theme(i),
            SlideCommand::Show { from_current } => {
                let from = from_current.then(|| e.current());
                self.show = Some(self.show_from(from));
                Ok(())
            }
            SlideCommand::SlideShow(c) => self.slide_show(c, window, cx),
        };
        self.report(r, window, cx);
    }

    /// Formatting from the ribbon or a key, for the text or shapes chosen.
    /// Shows the selected text in a font without changing it; `None` ends that.
    pub fn try_font(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        match name {
            Some(name) => self.editor.try_out(|e| {
                let _ = e.set_font(name);
            }),
            None => {
                self.editor.end_trial();
            }
        }
        cx.notify();
    }

    pub fn format(&mut self, command: FormatCommand, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.editor.end_trial();
        let e = &mut self.editor;
        let r = match command {
            FormatCommand::Bold => e.toggle_bold(),
            FormatCommand::Italic => e.toggle_italic(),
            FormatCommand::Underline => e.toggle_underline(),
            FormatCommand::Strike => e.toggle_strike(),
            FormatCommand::Align(a) => e.set_align(match a {
                ParaAlign::Left => Align::Left,
                ParaAlign::Center => Align::Center,
                ParaAlign::Right => Align::Right,
                ParaAlign::Justify => Align::Justify,
            }),
            FormatCommand::Bullets => e.toggle_bullets(),
            FormatCommand::Numbers => e.toggle_numbers(),
            FormatCommand::Indent(more) => e.change_level(if more { 1 } else { -1 }),
            FormatCommand::Size(pt) => e.set_size(pt),
            FormatCommand::Grow(up) => {
                let now = e.text_state().size.unwrap_or(18.0);
                e.set_size(next_size(now, up))
            }
            FormatCommand::Font(name) => e.set_font(&name),
            FormatCommand::Color(c) => e.set_color(c),
            FormatCommand::LineSpacing(l) => e.format_paragraphs(
                "Line spacing",
                vec![ed_model::slides::SlideParaProp::LineSpacing(Some(
                    Spacing::Percent((l * 100_000.0).round() as i32),
                ))],
            ),
            FormatCommand::ParaSpacing(before, after) => e.format_paragraphs(
                "Paragraph spacing",
                vec![
                    ed_model::slides::SlideParaProp::SpaceBefore(Some(Spacing::Points(
                        (before * 100.0) as i32,
                    ))),
                    ed_model::slides::SlideParaProp::SpaceAfter(Some(Spacing::Points(
                        (after * 100.0) as i32,
                    ))),
                ],
            ),
            FormatCommand::Highlight(_) | FormatCommand::Style(_) => Ok(()),
        };
        self.report(r, window, cx);
    }

    // ---- Keys ----

    fn editing(&self) -> bool {
        self.editor.editing_text().is_some()
    }

    fn go(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.go_to(index);
        self.changed(window, cx);
    }

    fn motion(&mut self, m: Motion, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            let (by, rows) = match m {
                Motion::Left | Motion::WordLeft => (-1, false),
                Motion::Right | Motion::WordRight => (1, false),
                Motion::Up => (-1, true),
                Motion::Down => (1, true),
                Motion::LineStart | Motion::DocStart => (isize::MIN, false),
                Motion::LineEnd | Motion::DocEnd => (isize::MAX, false),
            };
            self.sorter_step(by, rows, extend);
            return self.changed(window, cx);
        }
        if self.outline_motion(m, extend) {
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
            return;
        }
        if self.editing() {
            self.editor.move_caret(m, extend);
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
            return;
        }
        if !self.editor.selected_shapes().is_empty() && !self.strip_active {
            let step = if matches!(m, Motion::WordLeft | Motion::WordRight) {
                FINE_NUDGE
            } else {
                NUDGE
            };
            let (dx, dy) = match m {
                Motion::Left | Motion::WordLeft => (-step, 0),
                Motion::Right | Motion::WordRight => (step, 0),
                Motion::Up => (0, -step),
                Motion::Down => (0, step),
                _ => (0, 0),
            };
            if dx != 0 || dy != 0 {
                let r = self.editor.move_shapes(dx, dy, true);
                self.report(r, window, cx);
            }
            return;
        }
        let cur = self.editor.current();
        let to = match m {
            Motion::Left | Motion::Up | Motion::WordLeft => cur.saturating_sub(1),
            Motion::Right | Motion::Down | Motion::WordRight => cur + 1,
            Motion::LineStart | Motion::DocStart => 0,
            Motion::LineEnd | Motion::DocEnd => self.editor.slide_count().saturating_sub(1),
        };
        self.go(to, window, cx);
    }

    fn prev(&mut self, _: &PrevSlide, w: &mut Window, cx: &mut Context<Self>) {
        let i = self.editor.current().saturating_sub(1);
        self.go(i, w, cx);
    }

    fn next(&mut self, _: &NextSlide, w: &mut Window, cx: &mut Context<Self>) {
        let i = self.editor.current() + 1;
        self.go(i, w, cx);
    }

    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        if self.editing() {
            let r = self.editor.backspace();
            self.report(r, w, cx);
        } else {
            self.delete(&Delete, w, cx);
        }
    }

    fn delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            return self.sorter_delete(w, cx);
        }
        let r = if self.editing() {
            self.editor.delete_forward()
        } else if !self.editor.selected_shapes().is_empty() && !self.strip_active {
            self.editor.delete_shapes()
        } else if self.strip_active {
            self.editor.delete_slide()
        } else {
            Ok(())
        };
        self.report(r, w, cx);
    }

    fn newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            self.toggle_sorter();
            self.changed(w, cx);
        } else if self.in_outline() {
            self.outline_enter(w, cx);
        } else if self.editing() {
            self.correct_typing('\n', true, cx);
            let r = self.editor.newline();
            self.report(r, w, cx);
        } else if self.strip_active {
            self.new_slide(&NewSlideKey, w, cx);
        } else {
            self.edit_selected(w, cx);
        }
    }

    /// Enter on one selected shape: type in it, all its text selected.
    fn edit_selected(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(slide), [id]) = (self.editor.current_slide(), self.editor.selected_shapes())
        else {
            return;
        };
        let loc = TextLoc::shape(slide, *id);
        let can = self
            .editor
            .presentation()
            .shape(slide, *id)
            .is_some_and(|s| matches!(s.kind, ShapeKind::Auto(_)));
        if can {
            self.editor.edit_text_at(loc.at(0, 0));
            self.editor.select_all_text();
            self.changed(w, cx);
        }
    }

    fn line_break(&mut self, _: &LineBreak, w: &mut Window, cx: &mut Context<Self>) {
        if self.editing() {
            let r = self.editor.line_break();
            self.report(r, w, cx);
        }
    }

    fn tab(&mut self, _: &Tab, w: &mut Window, cx: &mut Context<Self>) {
        if self.in_outline() {
            self.outline_level(true, w, cx);
        } else if self.editing() {
            let r = self.editor.tab(false);
            self.report(r, w, cx);
        } else {
            self.cycle_selection(1, w, cx);
        }
    }

    fn back_tab(&mut self, _: &BackTab, w: &mut Window, cx: &mut Context<Self>) {
        if self.in_outline() {
            self.outline_level(false, w, cx);
        } else if self.editing() {
            let r = self.editor.tab(true);
            self.report(r, w, cx);
        } else {
            self.cycle_selection(-1, w, cx);
        }
    }

    /// Tab without text: select the next shape in drawing order.
    fn cycle_selection(&mut self, by: isize, w: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            return;
        }
        let Some(slide) = self
            .editor
            .current_slide()
            .and_then(|s| self.editor.presentation().slide(s))
        else {
            return;
        };
        let ids: Vec<ShapeId> = slide.shapes.iter().map(|s| s.id).collect();
        if ids.is_empty() {
            return;
        }
        let now = self
            .editor
            .selected_shapes()
            .first()
            .and_then(|id| ids.iter().position(|x| x == id));
        let n = ids.len() as isize;
        let next = match now {
            Some(i) => (i as isize + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        };
        self.editor.select_shapes(vec![ids[next as usize]]);
        self.changed(w, cx);
    }

    fn select_all(&mut self, _: &SelectAll, w: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            self.sorter_select_all();
        } else if self.editing() {
            self.editor.select_all_text();
        } else {
            self.editor.select_all_shapes();
        }
        self.changed(w, cx);
    }

    fn escape(&mut self, _: &Escape, w: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            self.toggle_sorter();
        } else if self.effects_taken.take().is_some()
            || self.painting.take().is_some()
            || std::mem::take(&mut self.cropping)
        {
            // That was all it did.
        } else if self.inserting.take().is_none() && self.press.take().is_none() {
            if self.editing() {
                self.editor.end_text();
            } else {
                // Out of a group first, then nothing selected.
                let e = &self.editor;
                let slide = e.current_slide().and_then(|s| e.presentation().slide(s));
                let group = e.selected_shapes().first().and_then(|id| {
                    let top = slide?.outermost(*id)?.id;
                    (top != *id).then_some(top)
                });
                self.editor.select_shapes(group.into_iter().collect());
            }
        }
        self.changed(w, cx);
    }

    fn bold(&mut self, _: &Bold, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Bold, w, cx);
    }
    fn italic(&mut self, _: &Italic, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Italic, w, cx);
    }
    fn underline(&mut self, _: &Underline, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Underline, w, cx);
    }
    fn align_left(&mut self, _: &AlignLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Left), w, cx);
    }
    fn align_center(&mut self, _: &AlignCenter, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Center), w, cx);
    }
    fn align_right(&mut self, _: &AlignRight, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Right), w, cx);
    }
    fn justify(&mut self, _: &Justify, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Justify), w, cx);
    }
    fn grow(&mut self, _: &Grow, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Grow(true), w, cx);
    }
    fn shrink(&mut self, _: &Shrink, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Grow(false), w, cx);
    }

    fn undo(&mut self, _: &Undo, w: &mut Window, cx: &mut Context<Self>) {
        self.forget_correction(cx);
        self.undo_step();
        self.changed(w, cx);
    }

    fn redo(&mut self, _: &Redo, w: &mut Window, cx: &mut Context<Self>) {
        self.redo_step();
        self.changed(w, cx);
    }

    fn new_slide(&mut self, _: &NewSlideKey, w: &mut Window, cx: &mut Context<Self>) {
        if self.master_takes(&SlideCommand::NewSlide(0), w, cx) {
            return;
        }
        let layouts = self.editor.layouts();
        let pick = layouts.get(1).or(layouts.first()).map(|l| l.0);
        if let Some(layout) = pick {
            let r = self.editor.add_slide(layout);
            self.report(r, w, cx);
        }
    }

    fn duplicate(&mut self, _: &DuplicateKey, w: &mut Window, cx: &mut Context<Self>) {
        let shapes_chosen =
            !self.editor.selected_shapes().is_empty() && !self.strip_active && !self.editing();
        let r = if shapes_chosen {
            let shapes = self.editor.copy_shapes();
            self.editor.paste_shapes(&shapes)
        } else {
            self.editor.duplicate_slide()
        };
        self.report(r, w, cx);
    }

    fn show_from_start(&mut self, _: &ShowFromStart, w: &mut Window, cx: &mut Context<Self>) {
        self.command(
            SlideCommand::Show {
                from_current: false,
            },
            w,
            cx,
        );
    }

    fn show_from_current(&mut self, _: &ShowFromCurrent, w: &mut Window, cx: &mut Context<Self>) {
        self.command(SlideCommand::Show { from_current: true }, w, cx);
    }

    fn find_key(&mut self, _: &FindKey, w: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarKind::Find, w, cx);
    }

    fn replace_key(&mut self, _: &ReplaceKey, w: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarKind::Replace, w, cx);
    }

    fn link_key(&mut self, _: &LinkKey, w: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarKind::Link, w, cx);
    }

    fn find_again(&mut self, _: &FindAgain, w: &mut Window, cx: &mut Context<Self>) {
        self.find(false, w, cx);
    }

    fn find_before(&mut self, _: &FindBefore, w: &mut Window, cx: &mut Context<Self>) {
        if self.bar.is_none() && !self.editor.selected_shapes().is_empty() {
            return self.next_case(w, cx);
        }
        self.find(true, w, cx);
    }

    fn copy_format(&mut self, _: &CopyFormat, _: &mut Window, _: &mut Context<Self>) {
        self.kept_format = self.editor.copy_format();
    }

    fn paste_format(&mut self, _: &PasteFormat, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(format) = self.kept_format.clone() {
            let r = self.editor.paint_format(&format);
            self.report(r, w, cx);
        }
    }

    fn group_key(&mut self, _: &GroupKey, w: &mut Window, cx: &mut Context<Self>) {
        self.command(SlideCommand::Group, w, cx);
    }

    fn ungroup_key(&mut self, _: &UngroupKey, w: &mut Window, cx: &mut Context<Self>) {
        self.command(SlideCommand::Ungroup, w, cx);
    }

    // ---- Mouse ----

    fn local(&self, p: gpui::Point<Pixels>) -> Point {
        Point::new(
            (p.x - self.origin.x).as_f32(),
            (p.y - self.origin.y).as_f32(),
        )
    }

    /// The handle of the one selected shape at `p` (slide pixels).
    fn handle_at(&mut self, p: Point, scale: f32) -> Option<(ShapeId, Handle)> {
        let [id] = self.editor.selected_shapes() else {
            return None;
        };
        let id = *id;
        if self.editing() {
            return None;
        }
        let scene = self.editor.scene(self.editor.current())?;
        let b = scene.shape(id)?;
        let tol = (HANDLE + 2.0) / scale;
        handles(
            b.frame,
            b.degrees,
            b.flip_h,
            b.flip_v,
            b.kind == BoxKind::Line,
        )
        .into_iter()
        .find(|(_, q)| (q.x - p.x).abs() <= tol && (q.y - p.y).abs() <= tol)
        .map(|(h, _)| (id, h))
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.end_preview(window);
        self.stop_effects(window);
        if self.sorter.is_some() {
            return self.sorter_down(ev, cx);
        }
        let Some(g) = self.geometry else { return };
        let at = self.local(ev.position);
        let count = self.editor.slide_count();
        if at.x < g.strip && self.outline.is_some() {
            return self.outline_down(ev, at, window, cx);
        }
        self.leave_outline();
        if at.x < g.strip {
            self.strip_active = true;
            if self.press_proposed_strip(&g, at, cx) {
                self.strip_active = false;
                return;
            }
            if self.press_section(&g, at, ev.click_count, window, cx) {
                return;
            }
            if let Some(i) = self.strip(&g).thumb_at(at, self.strip_scroll) {
                self.editor.go_to(i);
                self.followed = Some(i);
                self.press = Some(Press::Thumb {
                    from: i,
                    y: at.y,
                    dragging: false,
                    gap: i,
                });
            }
            self.changed(window, cx);
            return;
        }
        self.strip_active = false;
        // A slide that is only proposed can be looked at.
        if self.is_viewing_proposed() {
            return self.tell_to_accept(cx);
        }
        if count == 0 {
            return;
        }
        if g.sheet.is_some() {
            return self.page_down(&g, at, ev.click_count, window, cx);
        }
        if self.press_edge(&g, at) {
            cx.notify();
            return;
        }
        let p = g.to_slide(at);
        let extend = ev.modifiers.shift || ev.modifiers.control;
        if let Some(kind) = self.inserting {
            self.press = Some(Press::Insert {
                kind,
                start: p,
                now: p,
            });
            cx.notify();
            return;
        }
        if let Some(id) = self.mark_at(&g, at) {
            self.press = Some(Press::Comment {
                id,
                start: at,
                dx: 0.0,
                dy: 0.0,
            });
            cx.notify();
            return;
        }
        if let Some(i) = self.effect_mark_at(&g, at) {
            self.editor.choose_animation(i);
            self.changed(window, cx);
            return;
        }
        if let Some((id, handle)) = self.form_handle_at(p, g.scale) {
            self.press_form(id, handle);
            cx.notify();
            return;
        }
        if let Some((id, handle)) = self.handle_at(p, g.scale) {
            let Some(t) = self.editor.transform_of(id) else {
                return;
            };
            let crop = self.editor.crop_of(id).filter(|_| self.cropping);
            self.press = Some(if let (Some(crop), true) = (crop, tools::crops(handle)) {
                Press::Crop {
                    id,
                    handle,
                    start: p,
                    from: (t, crop),
                    now: (t, crop),
                }
            } else if handle == Handle::Rotate {
                Press::Rotate {
                    id,
                    from: t,
                    now: t,
                }
            } else {
                Press::Resize {
                    id,
                    handle,
                    start: p,
                    from: t,
                    now: t,
                }
            });
            cx.notify();
            return;
        }
        let Some(scene) = self.editor.scene(self.editor.current()) else {
            return;
        };
        let Some(slide) = self.editor.current_slide() else {
            return;
        };
        let tol = 4.0 / g.scale;
        // In the text being edited: place the caret or select.
        if let Some(loc) = self.editor.editing_text()
            && let Some(b) = scene.shape(loc.shape)
            && b.hit(p, tol)
            && !ev.modifiers.control
        {
            let q = b.text_affine().invert().map_or(p, |i| i.apply(p));
            let in_loc = match loc.cell {
                Some(_) => cell_at(b, q).unwrap_or(loc),
                None => loc,
            };
            if ev.click_count >= 2 && !ev.modifiers.shift {
                self.editor.select_word_at(in_loc, q);
                if ev.click_count > 2 {
                    ed_grid::select_paragraph(&mut self.editor);
                }
            } else {
                self.editor.click_text(in_loc, q, ev.modifiers.shift);
            }
            self.press = Some(Press::Text(in_loc));
            self.changed(window, cx);
            return;
        }
        self.enter = None;
        let Some(mut b) = scene.shape_at(p, tol).cloned() else {
            if let Some(i) = self.guide_at(p, tol) {
                // Ctrl drags a new guide off this one.
                let i = if ev.modifiers.control {
                    self.guides.push(self.guides[i]);
                    self.guides.len() - 1
                } else {
                    i
                };
                self.press = Some(Press::Guide(i));
                cx.notify();
                return;
            }
            self.editor.select_shapes(Vec::new());
            self.press = Some(Press::Band { start: p, now: p });
            self.changed(window, cx);
            return;
        };
        if b.kind == BoxKind::Group
            && !extend
            && let Some(inner) = scene.inside_at(b.id, p, tol)
        {
            let selected = self.editor.selected_shapes();
            let inside = |id: &ShapeId| scene.shape(*id).is_some_and(|s| s.group == Some(b.id));
            if selected.contains(&b.id) {
                self.enter = Some(inner.id);
            } else if selected.iter().any(inside) {
                b = inner.clone();
            }
        }
        let start_move = Press::Move {
            start: p,
            moving: false,
            dx: 0.0,
            dy: 0.0,
            guides: Vec::new(),
        };
        if extend {
            self.editor.toggle_shape(b.id);
            self.press = Some(start_move);
            self.changed(window, cx);
            return;
        }
        let selected = self.editor.selected_shapes().contains(&b.id);
        let q = b.text_affine().invert().map_or(p, |i| i.apply(p));
        let border = {
            let f = b.frame;
            let edge = 6.0 / g.scale;
            q.x < f.x + edge || q.x > f.x + f.w - edge || q.y < f.y + edge || q.y > f.y + f.h - edge
        };
        let text_loc = match b.kind {
            BoxKind::Shape if self.editor.click_types(b.id) => Some(TextLoc::shape(slide, b.id)),
            BoxKind::Table => cell_at(&b, q),
            _ => None,
        };
        let several = selected && self.editor.selected_shapes().len() > 1;
        match text_loc {
            Some(loc) if !border && !several => {
                if ev.click_count >= 2 {
                    self.editor.select_word_at(loc, q);
                    if ev.click_count > 2 {
                        ed_grid::select_paragraph(&mut self.editor);
                    }
                } else {
                    self.editor.click_text(loc, q, false);
                }
                self.press = Some(Press::Text(loc));
            }
            _ => {
                if !selected {
                    self.editor.select_shapes(vec![b.id]);
                } else if self.editing() {
                    self.editor.end_text();
                }
                if ev.click_count >= 2 && self.chart_chosen() {
                    self.press = None;
                    self.changed(window, cx);
                    self.open_numbers(window, cx);
                    return;
                }
                if ev.click_count >= 2 {
                    self.open_object_tab();
                }
                self.press = Some(start_move);
            }
        }
        self.changed(window, cx);
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            return self.sorter_move(ev, cx);
        }
        let Some(g) = self.geometry else { return };
        let Some(press) = self.press.clone() else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            cx.notify();
            return;
        }
        let at = self.local(ev.position);
        let p = g.to_slide(at);
        let shift = ev.modifiers.shift;
        if let Press::Form { id, handle } = press {
            return self.drag_form((id, handle), p, window, cx);
        }
        if let Press::Bar { along, grip } = press {
            self.drag_bar(along, grip, at);
            return cx.notify();
        }
        self.press = Some(match press {
            Press::Thumb {
                from, y, dragging, ..
            } if !dragging && (at.y - y).abs() < DRAG_START => Press::Thumb {
                from,
                y,
                dragging,
                gap: from,
            },
            Press::Thumb { from, y, .. } => {
                if at.y < 10.0 {
                    self.strip_scroll = (self.strip_scroll - 12.0).max(0.0);
                } else if at.y > g.height - 10.0 {
                    self.scroll_strip(12.0);
                }
                Press::Thumb {
                    from,
                    y,
                    dragging: true,
                    gap: self.drop_gap(&g, at.y),
                }
            }
            Press::Outline => {
                self.outline_drag(at);
                Press::Outline
            }
            Press::Text(loc) => {
                let q = self
                    .editor
                    .scene(self.editor.current())
                    .and_then(|s| s.shape(loc.shape).and_then(|b| b.text_affine().invert()))
                    .map_or(p, |i| i.apply(p));
                let over = loc.cell.and_then(|_| self.cell_under(loc, q));
                match over.filter(|c| Some(*c) != loc.cell) {
                    Some(cell) => self.editor.select_cells(loc, cell),
                    None if self.editor.cell_selection().is_some() => {
                        self.editor.select_cells(loc, loc.cell.unwrap_or_default());
                    }
                    None => self.editor.click_text(loc, q, true),
                }
                window.notify_text_selection_changed(&self.focus);
                Press::Text(loc)
            }
            Press::Move { start, moving, .. } => {
                let (rx, ry) = (p.x - start.x, p.y - start.y);
                let moving = moving || (rx.hypot(ry) * g.scale) >= DRAG_START;
                let (dx, dy, guides) = if !moving {
                    (0.0, 0.0, Vec::new())
                } else {
                    let union = self.selection_union();
                    let mut targets = self.editor.snap_targets();
                    targets.extend(self.guide_targets());
                    let slide = self.editor.slide_size();
                    match union {
                        Some(u) if !ev.modifiers.alt => {
                            let (gx, gy) = self.to_grid(u, rx, ry);
                            snap(u, gx, gy, &targets, slide, 5.0 / g.scale)
                        }
                        _ => (rx, ry, Vec::new()),
                    }
                };
                Press::Move {
                    start,
                    moving,
                    dx,
                    dy,
                    guides,
                }
            }
            Press::Resize {
                id,
                handle,
                start,
                from,
                ..
            } => Press::Resize {
                id,
                handle,
                start,
                from,
                now: resize(from, handle, p.x - start.x, p.y - start.y, shift),
            },
            Press::Crop {
                id,
                handle,
                start,
                from,
                ..
            } => Press::Crop {
                id,
                handle,
                start,
                from,
                now: crop_to(from.0, from.1, handle, p.x - start.x, p.y - start.y),
            },
            Press::Guide(i) => {
                if let Some(g) = self.guides.get_mut(i) {
                    g.at = if g.upright { p.x } else { p.y };
                }
                Press::Guide(i)
            }
            Press::Comment { id, start, dx, dy } => {
                let (x, y) = (at.x - start.x, at.y - start.y);
                let still = (dx, dy) == (0.0, 0.0) && x.hypot(y) < DRAG_START;
                let (dx, dy) = if still { (0.0, 0.0) } else { (x, y) };
                Press::Comment { id, start, dx, dy }
            }
            Press::Rotate { id, from, .. } => Press::Rotate {
                id,
                from,
                now: Transform {
                    rotation: rotation_towards(from, p, shift),
                    ..from
                },
            },
            Press::Insert { kind, start, .. } => Press::Insert {
                kind,
                start,
                now: tools::drawn_to(kind, start, p, shift),
            },
            Press::Form { .. } | Press::Bar { .. } => press,
            Press::Band { start, .. } => Press::Band { start, now: p },
        });
        cx.notify();
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            return self.sorter_up(window, cx);
        }
        let Some(press) = self.press.take() else {
            return;
        };
        if let Press::Comment { id, dx, dy, .. } = press {
            return self.mark_released(id, (dx, dy), window, cx);
        }
        let clicked = matches!(press, Press::Text(_) | Press::Move { moving: false, .. });
        if clicked && let Some(r) = self.paint_effects() {
            return self.report(r, window, cx);
        }
        if self.painting.is_some() && clicked {
            let r = self.paint_clicked();
            return self.report(r, window, cx);
        }
        let r = match press {
            Press::Crop { id, from, now, .. } if now != from => {
                self.editor.crop_picture(id, now.0, now.1)
            }
            Press::Form { .. } => {
                self.editor.end_merge();
                Ok(())
            }
            Press::Guide(i) => {
                // Dragged off the slide, it goes.
                let (w, h) = self.editor.slide_size();
                let gone = |g: &Guide| g.at < 0.0 || g.at > if g.upright { w } else { h };
                if self.guides.get(i).is_some_and(gone) {
                    self.guides.remove(i);
                }
                Ok(())
            }
            Press::Thumb {
                from,
                dragging: true,
                gap,
                ..
            } => self.drop_slide(from, gap),
            Press::Move {
                moving: true,
                dx,
                dy,
                ..
            } => self.editor.move_shapes(emu(dx), emu(dy), false),
            Press::Move { moving: false, .. } => {
                if let Some(id) = self.enter.take() {
                    self.editor.select_shapes(vec![id]);
                }
                Ok(())
            }
            Press::Resize { id, from, now, .. } if now != from => {
                self.editor.set_transform(id, now, "Resize")
            }
            Press::Rotate { id, from, now } if now != from => {
                self.editor.set_transform(id, now, "Rotate")
            }
            Press::Insert { kind, start, now } => {
                self.inserting = None;
                let (w, h) = (now.x - start.x, now.y - start.y);
                let small = w.abs() < 4.0 && h.abs() < 4.0;
                let area = Rect::new(start.x.min(now.x), start.y.min(now.y), w.abs(), h.abs());
                let placed = self.draw_placeholder(area);
                let rect = match (small, kind) {
                    (true, NewShape::TextBox) => Rect::new(start.x, start.y, 240.0, 40.0),
                    (true, _) if kind.is_line() => Rect::new(start.x, start.y, 96.0, 0.0),
                    (true, _) => Rect::new(start.x, start.y, 96.0, 96.0),
                    (false, _) if kind.is_line() => Rect::new(start.x, start.y, w, h),
                    (false, _) => Rect::new(
                        start.x.min(now.x),
                        start.y.min(now.y),
                        w.abs().max(4.0),
                        h.abs().max(4.0),
                    ),
                };
                if kind != NewShape::TextBox {
                    self.open_object_tab();
                }
                placed.unwrap_or_else(|| self.editor.insert_shape(kind, rect).map(|_| ()))
            }
            Press::Band { start, now } => {
                let band = Rect::new(
                    start.x.min(now.x),
                    start.y.min(now.y),
                    (now.x - start.x).abs(),
                    (now.y - start.y).abs(),
                );
                if band.w > 1.0 || band.h > 1.0 {
                    let ids = self
                        .editor
                        .scene(self.editor.current())
                        .map(|s| {
                            s.shapes
                                .iter()
                                .filter(|b| contains(band, b.frame))
                                .map(|b| b.id)
                                .collect()
                        })
                        .unwrap_or_default();
                    self.editor.select_shapes(ids);
                }
                Ok(())
            }
            _ => Ok(()),
        };
        self.report(r, window, cx);
    }

    /// The box around the selected shapes, slide pixels, unturned.
    fn selection_union(&mut self) -> Option<Rect> {
        let ids = self.editor.selected_shapes().to_vec();
        let scene = self.editor.scene(self.editor.current())?;
        let frames: Vec<Rect> = ids
            .iter()
            .filter_map(|id| Some(scene.shape(*id)?.frame))
            .collect();
        let x0 = frames.iter().map(|f| f.x).reduce(f32::min)?;
        let y0 = frames.iter().map(|f| f.y).reduce(f32::min)?;
        let x1 = frames.iter().map(|f| f.x + f.w).reduce(f32::max)?;
        let y1 = frames.iter().map(|f| f.y + f.h).reduce(f32::max)?;
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    fn scroll_strip(&mut self, dy: f32) {
        let Some(g) = self.geometry else { return };
        let max = (self.strip(&g).height() - g.height).max(0.0);
        self.strip_scroll = (self.strip_scroll + dy).clamp(0.0, max);
    }

    fn scroll(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let dy = -ev.delta.pixel_delta(gpx(20.0)).y.as_f32();
        let p = self.local(ev.position);
        if let Some(s) = &mut self.sorter {
            s.scroll_by(dy, self.editor.slide_count());
        } else if p.x < self.geometry.map_or(STRIP, |g| g.strip) {
            if self.outline.is_some() {
                self.scroll_outline(dy);
            } else if !self.scroll_proposed_strip(dy) {
                self.scroll_strip(dy);
            }
        } else if self.is_viewing_proposed() {
            return;
        } else if self.wheel_on_slide(ev, p) {
            window.notify_text_input_changed(&self.focus);
        } else {
            self.wheel += dy;
            while self.wheel >= WHEEL_STEP {
                self.wheel -= WHEEL_STEP;
                let i = self.editor.current() + 1;
                if i < self.editor.slide_count() {
                    self.editor.go_to(i);
                    self.show_edge(true);
                }
            }
            while self.wheel <= -WHEEL_STEP {
                self.wheel += WHEEL_STEP;
                let i = self.editor.current().saturating_sub(1);
                if i != self.editor.current() {
                    self.editor.go_to(i);
                    self.show_edge(false);
                }
            }
            window.notify_text_input_changed(&self.focus);
        }
        cx.notify();
    }

    /// Keeps the current slide's thumbnail in view when it changes.
    fn follow(&mut self, g: &Geometry) {
        let cur = self.editor.current();
        if self.followed == Some(cur) {
            return;
        }
        self.followed = Some(cur);
        self.unfold(cur);
        let Some(r) = self.strip(g).thumb(cur, self.strip_scroll) else {
            return;
        };
        if r.y < 0.0 {
            self.strip_scroll += r.y - STRIP_TOP;
        } else if r.y + r.h > g.height {
            self.strip_scroll += r.y + r.h - g.height + STRIP_TOP;
        }
        self.strip_scroll = self.strip_scroll.max(0.0);
    }

    // ---- Drawing ----

    /// Prepaint: everything the element shows, from its top left.
    fn build(&mut self, bounds: Bounds<Pixels>, focused: bool) -> Layers {
        self.origin = bounds.origin;
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        if self.sorter.is_some() {
            self.geometry = None;
            return self.build_sorter(w, h);
        }
        let (sw, sh) = self.editor.slide_size();
        self.geometry = Some(Geometry::zoomed(w, h, sw, sh, &self.zoom));
        self.reveal_caret();
        let g = Geometry::zoomed(w, h, sw, sh, &self.zoom);
        self.geometry = Some(g);
        if self.outline.is_none() {
            self.follow(&g);
        }
        let mut layers = Layers::of(vec![
            Item::Rect {
                rect: Rect::new(0.0, 0.0, g.strip, h),
                color: themed(ed_ui::theme::RIBBON),
            },
            Item::Rect {
                rect: Rect::new(g.strip, 0.0, (w - g.strip).max(0.0), h),
                color: canvas_color(),
            },
            Item::Line {
                from: Point::new(g.strip - 0.5, 0.0),
                to: Point::new(g.strip - 0.5, h),
                width: 1.0,
                color: edge_color(),
            },
        ]);
        if !self.outline_layers(&g, focused, &mut layers) {
            self.thumbnails(&g, &mut layers);
        }
        // The caret is where the keys go.
        let focused = focused && !self.in_outline();
        if self.page_layers(&g, &mut layers) {
            return layers;
        }
        if self.editor.slide_count() > 0 {
            let items = &mut Vec::new();
            let s = g.slide;
            items.push(Item::Rect {
                rect: Rect::new(s.x - 1.0, s.y - 1.0, s.w + 2.0, s.h + 2.0),
                color: edge_color(),
            });
            let cur = self.editor.current();
            let mut list = self
                .editor
                .slide_list(cur, g.scale, Point::new(s.x, s.y), true);
            format_tones::without_colors(&mut list.items, s, self.zoom.tones);
            items.extend(list.items);
            self.line_marks(&g, items);
            self.spelling_marks(&g, items);
            self.selection_marks(&g, items);
            items.extend(
                self.editor
                    .text_overlay(g.scale, Point::new(s.x, s.y), focused),
            );
            self.press_marks(&g, items);
            self.comment_marks(&g, items);
            self.effect_marks(&g, items);
            self.bar_marks(&g, items);
            let list = DisplayList {
                items: std::mem::take(items),
            };
            layers.clipped(g.canvas, list);
            self.ruler_marks(&g, layers.open());
        }
        layers
    }

    fn thumbnails(&mut self, g: &Geometry, layers: &mut Layers) {
        let cur = self.editor.current();
        let strip = self.strip(g);
        for i in strip.seen(self.strip_scroll, g.height) {
            let Some(r) = strip.thumb(i, self.strip_scroll) else {
                continue;
            };
            let frame = if i == cur {
                Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0)
            } else {
                Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0)
            };
            layers.open().push(Item::Rect {
                rect: frame,
                color: match self.proposed_edge(i) {
                    Some(color) => color,
                    None if i == cur => ACCENT,
                    None => edge_color(),
                },
            });
            let at = Point::new(r.x, r.y);
            let mut list = self.editor.slide_list(i, g.thumb_scale, at, false);
            format_tones::without_colors(&mut list.items, r, self.zoom.tones);
            layers.clipped(r, list);
            let hidden = self.editor.is_hidden(i);
            if hidden {
                layers.open().push(Item::Rect {
                    rect: r,
                    color: Color(0xFFFFFF99),
                });
            }
            let label = (i + 1).to_string();
            let shaped = self.editor.shaper().shape(&label, 12.0);
            let x = NUMBERS - 8.0 - shaped.width;
            layers.open().push(Item::Glyphs {
                origin: Point::new(x, r.y + 12.0),
                size: 12.0,
                color: if i == cur { ACCENT } else { number_color() },
                glyphs: shaped.glyphs,
            });
            if hidden {
                layers.open().push(Item::Line {
                    from: Point::new(x - 2.0, r.y + 13.0),
                    to: Point::new(NUMBERS - 6.0, r.y + 1.0),
                    width: 1.0,
                    color: number_color(),
                });
            }
        }
        if let Some(Press::Thumb {
            dragging: true,
            gap,
            ..
        }) = self.press
        {
            self.drop_mark(g, gap, layers);
        }
        self.section_heads(g, layers);
    }

    /// Frames of the selected shapes and the handles of a single one.
    fn selection_marks(&mut self, g: &Geometry, items: &mut Vec<Item>) {
        let ids = self.editor.selected_shapes().to_vec();
        if ids.is_empty() {
            return;
        }
        let editing = self.editor.editing_text().map(|l| l.shape);
        let Some(scene) = self.editor.scene(self.editor.current()) else {
            return;
        };
        let to = g.to_element();
        let width = 1.0 / g.scale;
        for id in &ids {
            let Some(b) = scene.shape(*id) else { continue };
            let turn = b.affine();
            if Some(*id) == editing {
                items.push(to.item(&dashed_frame(b.frame, &turn, 4.0 / g.scale, width)));
            } else if b.kind != BoxKind::Line {
                items.push(to.item(&frame_path(b.frame, &turn, SELECT, width)));
            }
            if ids.len() > 1 || Some(*id) == editing {
                continue;
            }
            let center = Point::new(b.frame.x + b.frame.w / 2.0, b.frame.y + b.frame.h / 2.0);
            let line = b.kind == BoxKind::Line;
            if self.cropping && b.kind == BoxKind::Picture {
                let marks = tools::crop_marks(b.frame, &turn, g.scale);
                items.extend(marks.iter().map(|m| to.item(m)));
                continue;
            }
            for (h, q) in handles(b.frame, b.degrees, b.flip_h, b.flip_v, line) {
                let c = to.point(q);
                if h == Handle::Rotate {
                    let upright = Affine::rotation(center, b.degrees, false, false);
                    let top = to.point(upright.apply(Point::new(center.x, b.frame.y)));
                    items.push(Item::Line {
                        from: top,
                        to: c,
                        width: 1.0,
                        color: SELECT,
                    });
                }
                items.extend(handle_mark(c, h == Handle::Rotate));
            }
        }
        if editing.is_none() && !self.cropping {
            self.form_marks(|p| to.point(p), items);
        }
    }

    /// Ghosts and guides while dragging, and the box being drawn.
    fn press_marks(&mut self, g: &Geometry, items: &mut Vec<Item>) {
        let to = g.to_element();
        let width = 1.0 / g.scale;
        let ghost = |t: Transform| {
            let f = Rect::new(px(t.x), px(t.y), px(t.width), px(t.height));
            let turn = Affine::rotation(
                Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0),
                t.rotation as f32 / 60_000.0,
                t.flip_h,
                t.flip_v,
            );
            frame_path(f, &turn, GHOST, width)
        };
        match self.press.clone() {
            Some(Press::Move {
                moving: true,
                dx,
                dy,
                guides,
                ..
            }) => {
                for id in self.editor.selected_shapes().to_vec() {
                    if let Some(t) = self.editor.transform_of(id) {
                        let moved = Transform {
                            x: t.x + emu(dx),
                            y: t.y + emu(dy),
                            ..t
                        };
                        items.push(to.item(&ghost(moved)));
                    }
                }
                for (a, b) in guides {
                    items.push(Item::Line {
                        from: to.point(a),
                        to: to.point(b),
                        width: 1.0,
                        color: GUIDE,
                    });
                }
            }
            Some(Press::Resize { now, .. }) | Some(Press::Rotate { now, .. }) => {
                items.push(to.item(&ghost(now)));
            }
            Some(Press::Crop { id, now, .. }) => {
                let shape = self
                    .editor
                    .current_slide()
                    .and_then(|s| self.editor.presentation().shape(s, id));
                if let Some(ShapeKind::Picture(p)) = shape.map(|s| &s.kind) {
                    items.push(to.item(&tools::crop_ghost(now.0, now.1, &p.media)));
                }
                items.push(to.item(&ghost(now.0)));
            }
            Some(Press::Insert { kind, start, now }) => {
                let item = if kind.is_line() {
                    Item::Line {
                        from: start,
                        to: now,
                        width,
                        color: GHOST,
                    }
                } else {
                    frame_path(span(start, now), &Affine::IDENTITY, GHOST, width)
                };
                items.push(to.item(&item));
            }
            Some(Press::Band { start, now }) => {
                let r = span(start, now);
                items.push(to.item(&Item::Rect {
                    rect: r,
                    color: Color(0x5B9BD533),
                }));
                items.push(to.item(&frame_path(r, &Affine::IDENTITY, GHOST, width)));
            }
            _ => {}
        }
    }

    fn paint(&mut self, layers: &Layers, window: &mut Window, cx: &mut App) {
        let media = Some(&self.editor.presentation().media);
        let (origin, shaper) = (self.origin, self.editor.shaper());
        for (clip, list) in &layers.0 {
            let mask = clip.map(|r| ContentMask {
                bounds: Bounds::new(
                    point(origin.x + gpx(r.x), origin.y + gpx(r.y)),
                    size(gpx(r.w), gpx(r.h)),
                ),
            });
            window.with_content_mask(mask, |window| {
                self.painter.paint(list, origin, shaper, media, window, cx);
            });
        }
    }

    /// Slide pixels to window coordinates.
    fn window_rect(&self, r: Rect) -> Option<Bounds<Pixels>> {
        let g = self.geometry?;
        let s = g.to_element().rect(r);
        Some(Bounds::new(
            point(self.origin.x + gpx(s.x), self.origin.y + gpx(s.y)),
            size(gpx(s.w), gpx(s.h)),
        ))
    }
}

/// The box between two corners.
fn span(a: Point, b: Point) -> Rect {
    Rect::new(
        a.x.min(b.x),
        a.y.min(b.y),
        (b.x - a.x).abs(),
        (b.y - a.y).abs(),
    )
}

impl SlidesView {
    /// The cell at `q` of the table that `loc` is in.
    fn cell_under(&mut self, loc: TextLoc, q: Point) -> Option<(usize, usize)> {
        let scene = self.editor.scene(self.editor.current())?;
        cell_at(scene.shape(loc.shape)?, q)?.cell
    }
}

/// The table cell at `q` (slide pixels, unturned).
fn cell_at(b: &ed_slides::ShapeBox, q: Point) -> Option<TextLoc> {
    b.cells
        .iter()
        .find(|c| c.frame.contains(q))
        .and_then(|c| c.loc)
}

fn contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

/// A box's outline, turned, `width` thick.
fn frame_path(f: Rect, turn: &Affine, color: Color, width: f32) -> Item {
    let corners = [
        Point::new(f.x, f.y),
        Point::new(f.x + f.w, f.y),
        Point::new(f.x + f.w, f.y + f.h),
        Point::new(f.x, f.y + f.h),
    ];
    let mut cmds: Vec<PathCmd> = corners
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let q = turn.apply(*c);
            if i == 0 {
                PathCmd::MoveTo(q)
            } else {
                PathCmd::LineTo(q)
            }
        })
        .collect();
    cmds.push(PathCmd::Close);
    Item::Path {
        cmds,
        color,
        stroke: Some(width),
    }
}

/// The dashed frame of a shape whose text is being edited.
fn dashed_frame(f: Rect, turn: &Affine, dash: f32, width: f32) -> Item {
    let corners = [
        Point::new(f.x, f.y),
        Point::new(f.x + f.w, f.y),
        Point::new(f.x + f.w, f.y + f.h),
        Point::new(f.x, f.y + f.h),
        Point::new(f.x, f.y),
    ];
    let mut cmds = Vec::new();
    for w in corners.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let at = |s: f32| {
            turn.apply(Point::new(
                a.x + (b.x - a.x) * s / len,
                a.y + (b.y - a.y) * s / len,
            ))
        };
        let mut t = 0.0;
        while t < len {
            cmds.push(PathCmd::MoveTo(at(t)));
            cmds.push(PathCmd::LineTo(at((t + dash).min(len))));
            t += dash * 2.0;
        }
    }
    Item::Path {
        cmds,
        color: SELECT,
        stroke: Some(width),
    }
}

/// A white square grip with a grey edge, or a round one for turning.
fn handle_mark(c: Point, round: bool) -> Vec<Item> {
    let r = Rect::new(c.x - HANDLE, c.y - HANDLE, HANDLE * 2.0, HANDLE * 2.0);
    if round {
        let path = ed_slides::geom::ellipse(r);
        return vec![
            Item::Path {
                cmds: path.clone(),
                color: HANDLE_FILL,
                stroke: None,
            },
            Item::Path {
                cmds: path,
                color: SELECT,
                stroke: Some(1.0),
            },
        ];
    }
    vec![
        Item::Rect {
            rect: r,
            color: SELECT,
        },
        Item::Rect {
            rect: Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0),
            color: HANDLE_FILL,
        },
    ]
}

#[cfg(test)]
impl SlidesView {
    /// Undo or redo as the keys do it, also while the masters are open.
    pub(crate) fn step(&mut self, back: bool) {
        match back {
            true => self.undo_step(),
            false => self.redo_step(),
        }
    }

    /// What it shows beside the slides, for the test of all buttons.
    pub(crate) fn seen(&self) -> String {
        format!(
            "{:?}",
            (
                (self.zoom.fixed, self.zoom.ruler, self.bar.is_some()),
                (self.masters.is_some(), self.outline.is_some()),
                (self.notes.is_some(), self.sorter.is_some()),
                (self.animation_pane, self.presenter, self.cropping),
                (self.grid, self.show_guides, self.guides.len()),
                (self.painting.is_some(), self.effects_taken.is_some()),
                (self.preview.is_some(), self.playing.is_some()),
                (self.inserting.is_some(), self.show.is_some()),
                (self.sections.count_folded(), self.charts.is_open()),
                (self.editor.current(), self.editor.selected_shapes().len()),
            )
        )
    }
}

impl Focusable for SlidesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SlidesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_notes(cx);
        self.follow_speller(cx);
        self.check_shown(cx);
        self.fit_notes(cx);
        self.mark_notes(cx);
        let canvas = div()
            // One that is only proposed takes no keys.
            .key_context(match self.is_viewing_proposed() {
                true => "ProposedSlide",
                false => self.keys(CONTEXT),
            })
            .track_focus(&self.focus)
            .flex_1()
            .min_w_0()
            .h_full()
            .on_action(cx.listener(Self::copy_format))
            .on_action(cx.listener(Self::paste_format))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::fit_key))
            .on_action(cx.listener(Self::ruler_key))
            .on_action(cx.listener(Self::next_text))
            .on_action(cx.listener(Self::deeper))
            .on_action(cx.listener(Self::higher))
            .on_action(cx.listener(Self::titles_key))
            .on_action(cx.listener(Self::all_text_key))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::line_break))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::back_tab))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::bold))
            .on_action(cx.listener(Self::italic))
            .on_action(cx.listener(Self::underline))
            .on_action(cx.listener(Self::align_left))
            .on_action(cx.listener(Self::align_center))
            .on_action(cx.listener(Self::align_right))
            .on_action(cx.listener(Self::justify))
            .on_action(cx.listener(Self::grow))
            .on_action(cx.listener(Self::shrink))
            .on_action(cx.listener(Self::subscript))
            .on_action(cx.listener(Self::other_words))
            .on_action(cx.listener(Self::superscript))
            .on_action(cx.listener(Self::clear_letters))
            .on_action(cx.listener(Self::list_shapes))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_ours))
            .on_action(cx.listener(Self::paste_theirs))
            .on_action(cx.listener(Self::paste_text))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::new_slide))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::group_key))
            .on_action(cx.listener(Self::ungroup_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll));
        let canvas = on_motions(canvas, cx)
            .relative()
            .child(SlidesElement { view: cx.entity() })
            .children(self.render_preview(window))
            .children(self.render_clip(window, cx))
            .children(self.render_playing(window))
            .child(proposals::layer(cx.entity()));
        div()
            .key_context(self.keys(PAGE))
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(Self::show_from_start))
            .on_action(cx.listener(Self::show_from_current))
            .on_action(cx.listener(Self::find_key))
            .on_action(cx.listener(Self::replace_key))
            .on_action(cx.listener(Self::link_key))
            .on_action(cx.listener(Self::find_again))
            .on_action(cx.listener(Self::find_before))
            .on_action(cx.listener(Self::spelling_key))
            .on_action(cx.listener(Self::open_menu_key))
            .on_action(cx.listener(|v, _: &proposals::NextProposal, w, cx| {
                v.press_proposal(crate::proposed::Press::On, w, cx)
            }))
            .on_action(cx.listener(|v, _: &proposals::LastProposal, w, cx| {
                v.press_proposal(crate::proposed::Press::Back, w, cx)
            }))
            .on_action(cx.listener(|v, _: &proposals::AcceptProposal, w, cx| {
                v.press_proposal(crate::proposed::Press::Accept, w, cx)
            }))
            .on_action(cx.listener(|v, _: &proposals::RejectProposal, w, cx| {
                v.press_proposal(crate::proposed::Press::Reject, w, cx)
            }))
            .children(self.render_bar(cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .map(|d| match self.numbers_open() {
                        true => d.min_h(gpui::relative(0.5)),
                        false => d.min_h_0(),
                    })
                    .child(canvas)
                    .children(self.render_page_notes(cx))
                    .children(self.render_animations(cx))
                    .children(self.render_review(cx)),
            )
            .children(self.render_proposals(cx))
            .children(self.render_numbers(cx))
            // The notes come back when the small sheet closes.
            .children(match self.numbers_open() {
                true => None,
                false => self.render_notes(cx),
            })
            .relative()
            .children(self.render_dialog(window, cx))
            .children(self.render_kinds(window, cx))
            .children(self.render_menu(cx))
    }
}

impl EntityInputHandler for SlidesView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.editing().then(|| self.editor.text_utf16(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (range, reversed) = self.editor.selection_utf16()?;
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor.composition_utf16()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.end_composition();
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editing() {
            // Typing with one shape selected types into it.
            self.edit_selected(window, cx);
            if !self.editing() {
                return;
            }
            let r = self.editor.type_text(text);
            self.typed(text, cx);
            self.report(r, window, cx);
            return;
        }
        let r = self.editor.replace_utf16(range, text);
        self.typed(text, cx);
        self.report(r, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editing() {
            self.edit_selected(window, cx);
            if !self.editing() {
                return;
            }
        }
        let r = self.editor.compose_utf16(range, text, selected);
        self.report(r, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.editor.bounds_utf16(range)?;
        self.window_rect(r)
    }

    fn character_index_for_point(
        &mut self,
        p: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let g = self.geometry?;
        let q = g.to_slide(self.local(p));
        self.editor.offset_utf16_at(q)
    }
}

struct SlidesElement {
    view: Entity<SlidesView>,
}

impl Element for SlidesElement {
    type RequestLayoutState = ();
    type PrepaintState = Layers;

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
        window: &mut Window,
        cx: &mut App,
    ) -> Layers {
        let focused = self.view.read(cx).focus.is_focused(window);
        self.view.update(cx, |v, cx| {
            let before = v.view_state().zoom;
            let layers = v.build_shown(bounds, focused);
            if v.view_state().zoom != before {
                // The size is in the ribbon and below the slide, which are
                // drawn already.
                let view = cx.entity();
                window.defer(cx, move |_, cx| view.update(cx, |_, cx| cx.notify()));
            }
            layers
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        layers: &mut Layers,
        window: &mut Window,
        cx: &mut App,
    ) {
        let v = self.view.read(cx);
        let (focus, viewing) = (v.focus.clone(), v.is_viewing_proposed());
        if !viewing {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.view.update(cx, |v, cx| v.paint(layers, window, cx));
        });
    }
}

/// What the element shows, bottom to top; some of it only inside a box, so
/// that what lies beside a slide does not spill out of its thumbnail.
pub(super) struct Layers(Vec<(Option<Rect>, DisplayList)>);

impl Layers {
    fn of(items: Vec<Item>) -> Layers {
        Layers(vec![(None, DisplayList { items })])
    }

    /// The items on top, without a box.
    fn open(&mut self) -> &mut Vec<Item> {
        if self.0.last().is_none_or(|l| l.0.is_some()) {
            self.0.push((None, DisplayList::default()));
        }
        &mut self.0.last_mut().expect("one was just added").1.items
    }

    fn clipped(&mut self, to: Rect, list: DisplayList) {
        self.0.push((Some(to), list));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slide_is_fitted_and_centred_beside_the_strip() {
        // 1280 x 720 slide in a 1210 x 500 area: the canvas is 1000 wide
        // less 56 of margin, 500 high less 56; height limits: 444 / 720.
        let g = Geometry::new(1210.0, 500.0, 1280.0, 720.0);
        let scale = 444.0 / 720.0;
        assert!((g.scale - scale).abs() < 1e-5);
        let w = 1280.0 * scale;
        assert!((g.slide.x - (210.0 + (1000.0 - w) / 2.0)).abs() < 1e-3);
        assert!((g.slide.y - 28.0).abs() < 1e-3);
        // Element and slide pixels map back and forth.
        let p = Point::new(400.0, 100.0);
        let back = g.to_element().point(g.to_slide(p));
        assert!((back.x - p.x).abs() < 1e-3 && (back.y - p.y).abs() < 1e-3);
    }

    #[test]
    fn dropping_counts_the_slide_out_of_its_place() {
        // Slide 0 dropped in the gap before slide 3 ends at index 2.
        assert_eq!(drop_index(0, 3), 2);
        assert_eq!(drop_index(3, 0), 0);
        assert_eq!(drop_index(2, 2), 2);
        assert_eq!(drop_index(2, 3), 2);
    }

    #[test]
    fn every_required_key_is_bound() {
        let all: Vec<String> = key_bindings()
            .iter()
            .map(|b| {
                b.keystrokes()
                    .iter()
                    .map(|k| k.unparse(gpui::OperatingSystem::Windows))
                    .collect()
            })
            .collect();
        for k in [
            "pageup",
            "pagedown",
            "up",
            "down",
            "left",
            "right",
            "shift-left",
            "backspace",
            "delete",
            "enter",
            "tab",
            "shift-tab",
            "ctrl-a",
            "ctrl-b",
            "ctrl-i",
            "ctrl-u",
            "ctrl-c",
            "ctrl-x",
            "ctrl-v",
            "ctrl-z",
            "ctrl-y",
            "f5",
            "shift-f5",
            "escape",
            "ctrl-m",
            "ctrl-d",
            "ctrl-g",
            "ctrl-shift-g",
            "ctrl-f",
            "ctrl-h",
            "ctrl-k",
            "ctrl-shift-c",
            "ctrl-shift-v",
        ] {
            let want: String = gpui::Keystroke::parse(k)
                .unwrap()
                .unparse(gpui::OperatingSystem::Windows);
            assert!(all.contains(&want), "{k} not bound");
        }
    }
}
