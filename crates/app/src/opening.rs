//! What the window holds: the shell, and until the data file has answered a
//! plain page, so that a busy disk never leaves the window black.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use ed_ui::Shell;
use ed_ui::theme::{SURFACE, TEXT, rgb};
use gpui::{App, Context, Entity, Window, div, prelude::*, px};

/// The data file answers sooner than this unless something is wrong; a page
/// shown for less would only flicker.
const PATIENCE: Duration = Duration::from_millis(100);

pub struct Opening {
    shell: Option<Entity<Shell>>,
}

impl Opening {
    /// `build` makes the shell with what comes from `stores`.
    pub fn new<T: Send + 'static>(
        stores: Receiver<T>,
        build: impl FnOnce(T, &mut Window, &mut App) -> Entity<Shell> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        match stores.recv_timeout(PATIENCE) {
            Ok(stores) => {
                let shell = Some(build(stores, window, cx));
                return cx.new(|_| Self { shell });
            }
            Err(RecvTimeoutError::Disconnected) => panic!("the data file was not opened"),
            Err(RecvTimeoutError::Timeout) => {}
        }
        cx.new(|cx: &mut Context<Self>| {
            let late = cx.background_spawn(async move { stores.recv() });
            cx.spawn_in(window, async move |this, cx| {
                let stores = late.await.expect("the data file was not opened");
                this.update_in(cx, |this, window, cx| {
                    this.shell = Some(build(stores, window, cx));
                    cx.notify();
                })
                .ok();
            })
            .detach();
            Self { shell: None }
        })
    }
}

impl Render for Opening {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = div().size_full().bg(rgb(SURFACE)).text_color(rgb(TEXT));
        match &self.shell {
            Some(shell) => page.child(shell.clone()),
            None => page
                .flex()
                .flex_col()
                .children(ed_ui::frame::strip("Nexis", window))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .font_family("Segoe UI")
                        .text_size(px(15.))
                        .child("Getting your settings and recent files..."),
                ),
        }
    }
}
