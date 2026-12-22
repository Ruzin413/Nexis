//! The Slide Master view: the pages are shown and edited like slides, by an
//! editor that stands in for the one of the presentation.

use ed_model::slides::{PlaceholderKind, SlideError};
use ed_render::Rect;
use ed_slides::NewShape;
use ed_slides::masters_view::MasterView;
use ed_ui::SlideCommand;
use ed_ui::actions::{MasterCommand, PlaceKind, SlideMasterState, SlideViewCommand};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::SlidesView;
use super::outline::OutlineList;
use super::panes::Notes;
use crate::view::AppShaper;

pub(super) struct Masters {
    pub(super) view: MasterView<AppShaper>,
    /// The notes as they were shown.
    notes: Option<Notes>,
    outline: Option<OutlineList>,
    /// The Notes Page view was open.
    page: bool,
    /// How far the list of slides was scrolled.
    scroll: f32,
    /// What the box being drawn will be a place for.
    drawing: Option<PlaceKind>,
}

fn placeholder(kind: PlaceKind) -> PlaceholderKind {
    match kind {
        PlaceKind::Content => PlaceholderKind::Object,
        PlaceKind::Text => PlaceholderKind::Body,
        PlaceKind::Picture => PlaceholderKind::Picture,
        PlaceKind::Chart => PlaceholderKind::Chart,
        PlaceKind::Table => PlaceholderKind::Table,
        PlaceKind::Media => PlaceholderKind::Media,
    }
}

impl SlidesView {
    pub(super) fn master_state(&self) -> Option<SlideMasterState> {
        let v = &self.masters.as_ref()?.view;
        let s = v.state(&self.editor);
        Some(SlideMasterState {
            master: s.master,
            can_delete: v.can_delete(&self.editor),
            title: s.title,
            footers: s.footers,
            hidden_shapes: s.hidden_shapes,
        })
    }

    pub(super) fn master_command(
        &mut self,
        command: MasterCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use MasterCommand as M;
        window.focus(&self.focus, cx);
        match command {
            M::Open => self.open_masters(window, cx),
            M::Close => self.close_masters(cx),
            M::Rename => return self.ask_layout_name(window, cx),
            _ => {}
        }
        let r = match &mut self.masters {
            Some(m) => {
                let (v, e) = (&mut m.view, &mut self.editor);
                match command {
                    M::Open | M::Close | M::Rename => Ok(()),
                    M::InsertLayout => v.insert_layout(e),
                    M::Duplicate if !v.state(e).master => e.duplicate_slide(),
                    M::Duplicate => Ok(()),
                    M::Delete => v.delete(e),
                    M::Placeholder(kind) => {
                        m.drawing = Some(kind);
                        self.inserting = Some(NewShape::Rect);
                        e.select_shapes(Vec::new());
                        Ok(())
                    }
                    M::Title => v.toggle_title(e),
                    M::Footers => v.toggle_footers(e),
                    M::HideShapes => v.hide_shapes(e),
                }
            }
            None => Ok(()),
        };
        self.report(r, window, cx);
    }

    fn open_masters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.masters.is_some() {
            return;
        }
        let notes = self.notes.take();
        let outline = self.outline.take();
        self.zoom.wide = false;
        let page = std::mem::take(&mut self.zoom.page);
        self.sorter = None;
        self.leave_modes();
        let view = MasterView::open(&mut self.editor, crate::shaper());
        self.masters = Some(Masters {
            view,
            notes,
            outline,
            page,
            scroll: self.strip_scroll,
            drawing: None,
        });
        self.strip_scroll = 0.0;
        self.followed = None;
        window.focus(&self.focus, cx);
    }

    /// Puts the placeholder asked for where a box was drawn; `None` when
    /// it was to be a shape.
    pub(super) fn draw_placeholder(&mut self, area: Rect) -> Option<Result<(), SlideError>> {
        let m = self.masters.as_mut()?;
        let kind = placeholder(m.drawing.take()?);
        Some(m.view.insert_placeholder(&mut self.editor, kind, area))
    }

    /// Back to the slides. Nothing to do when they are shown.
    pub(super) fn close_masters(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.masters.take() else {
            return;
        };
        m.view.close(&mut self.editor);
        self.leave_modes();
        self.strip_scroll = m.scroll;
        self.followed = None;
        self.notes = m.notes;
        self.outline = m.outline;
        self.zoom.wide = self.outline.is_some();
        self.zoom.page = m.page;
        self.sync_notes(cx);
        cx.notify();
    }

    fn leave_modes(&mut self) {
        self.press = None;
        self.inserting = None;
        self.bar = None;
        self.cropping = false;
        self.painting = None;
    }

    /// Whether the Slide Master view did what `command` says, or it is
    /// nothing for a layout.
    pub(super) fn master_takes(
        &mut self,
        command: &SlideCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use SlideCommand as C;
        let Some(m) = &mut self.masters else {
            return false;
        };
        m.drawing = None;
        let instead = match command {
            C::NewSlide(_) => MasterCommand::InsertLayout,
            C::Duplicate => MasterCommand::Duplicate,
            C::Delete => MasterCommand::Delete,
            C::Show { .. } | C::SlideShow(_) => {
                self.close_masters(cx);
                return false;
            }
            C::Hide
            | C::Transition(_)
            | C::TransitionTime(_)
            | C::AdvanceOnClick(_)
            | C::AdvanceAfter(_)
            | C::TransitionToAll
            | C::Review(_)
            | C::Page(_)
            | C::ToggleNotes
            | C::ToggleSorter
            | C::Animate { .. }
            | C::AnimationStart(_)
            | C::AnimationTime(_)
            | C::RemoveAnimation
            | C::ToggleAnimationPane => return true,
            _ => return false,
        };
        self.command(C::View(SlideViewCommand::Master(instead)), window, cx);
        true
    }

    pub(super) fn undo_step(&mut self) {
        match &mut self.masters {
            Some(m) => m.view.undo(&mut self.editor),
            None => self.editor.undo(),
        };
    }

    pub(super) fn redo_step(&mut self) {
        match &mut self.masters {
            Some(m) => m.view.redo(&mut self.editor),
            None => self.editor.redo(),
        };
    }

    /// Brings what was just changed on a master or layout to the slides.
    pub(super) fn sync_masters(&mut self) {
        if let Some(m) = &mut self.masters {
            m.view.sync(&mut self.editor);
        }
    }

    fn ask_layout_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &self.masters else { return };
        let now = m.view.state(&self.editor);
        let title = if now.master {
            "Rename Master"
        } else {
            "Rename Layout"
        };
        let view = cx.entity();
        Dialog::new(title)
            .rows([Row::new("Name", Input::text("name", now.name))])
            .confirm("Rename")
            .on_ok(move |form, window, cx| {
                let name = form.text("name").trim().to_string();
                if name.is_empty() {
                    return Err("Give it a name.".into());
                }
                view.update(cx, |v, cx| {
                    let r: Result<(), SlideError> = match &mut v.masters {
                        Some(m) => m.view.rename(&mut v.editor, &name),
                        None => Ok(()),
                    };
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}
