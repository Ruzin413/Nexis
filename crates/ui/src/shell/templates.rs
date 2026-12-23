//! The place for templates covers the window, as the settings do. The app
//! gives the page, and a short list for the start page and File > New.

use std::path::PathBuf;

use gpui::{AnyElement, AnyView, Context, FocusHandle, Focusable, Window, div, prelude::*};

use super::Shell;

/// What is done with templates, for the app to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateCommand {
    /// A new file made from it, in one of its sets of colors.
    Use { id: String, set: usize },
    /// Opens the template itself, to change it.
    Edit(PathBuf),
    /// The open file becomes a template.
    Keep,
    /// Asks for the folder of the user's own.
    Folder,
}

#[derive(Default)]
pub(super) struct Part {
    page: Option<(AnyView, FocusHandle)>,
    pub strip: Option<AnyView>,
    open: bool,
}

impl Shell {
    pub fn set_templates_page(
        &mut self,
        view: AnyView,
        focus: FocusHandle,
        strip: AnyView,
        cx: &mut Context<Self>,
    ) {
        self.templates.page = Some((view, focus));
        self.templates.strip = Some(strip.clone());
        if let Some(home) = &self.home {
            home.update(cx, |h, cx| h.set_strip(Some(strip), cx));
        }
        cx.notify();
    }

    pub fn show_templates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, focus)) = &self.templates.page {
            window.focus(focus, cx);
            self.templates.open = true;
            self.menu = None;
            cx.notify();
        }
    }

    /// Back to the start page or the file below.
    pub fn close_templates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.templates.open) {
            return;
        }
        match &self.home {
            Some(home) => window.focus(&home.focus_handle(cx), cx),
            None if self.tab == 0 => window.focus(&self.focus, cx),
            None => {
                self.focus_editor(window, cx);
            }
        }
        cx.notify();
    }

    pub fn shows_templates(&self) -> bool {
        self.templates.open
    }

    pub(super) fn leave_templates(&mut self) {
        self.templates.open = false;
    }

    pub(super) fn templates_page(&self) -> Option<AnyElement> {
        let (view, _) = self
            .templates
            .page
            .as_ref()
            .filter(|_| self.templates.open)?;
        let page = div().flex_1().min_h_0().child(view.clone());
        Some(page.into_any_element())
    }
}
