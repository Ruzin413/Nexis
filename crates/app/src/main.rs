use gpui::{App, Context, Window, WindowOptions, div, prelude::*, rgb};

struct Shell;

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xffffff)).child("Editor")
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Shell))
            .detach_and_log_err(cx);
        cx.activate(true);
    });
}
