mod options;
mod paint;
mod raster;
mod stress;
mod view;

use ed_editor::Editor;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::{FakeShaper, Shaper, TextShaper};
use gpui::{
    App, AppContext, Bounds, Focusable, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};

use view::{AppShaper, Doc, DocumentView};

fn shaper() -> AppShaper {
    match TextShaper::bundled() {
        Ok(s) => AppShaper(Box::new(s)),
        Err(e) => {
            eprintln!("bundled fonts failed to load ({e}); using the fake shaper");
            AppShaper(Box::new(FakeShaper))
        }
    }
}

/// Rectangles, lines and glyph runs at known places, for checking painting
/// without the editor.
fn fixed_display_list(shaper: &dyn Shaper, font_size: f32) -> DisplayList {
    let mut items = vec![
        Item::Rect {
            rect: Rect {
                x: 20.0,
                y: 20.0,
                w: 200.0,
                h: 40.0,
            },
            color: Color(0xdde8ffff),
        },
        Item::Line {
            from: Point { x: 20.0, y: 70.5 },
            to: Point { x: 420.0, y: 70.5 },
            width: 1.0,
            color: Color(0x000000ff),
        },
        Item::Line {
            from: Point { x: 20.0, y: 80.0 },
            to: Point { x: 120.0, y: 120.0 },
            width: 2.0,
            color: Color(0xcc0000ff),
        },
    ];
    for (i, line) in stress::SAMPLE.lines().enumerate() {
        let shaped = shaper.shape(line, font_size);
        items.push(Item::Glyphs {
            origin: Point {
                x: 20.0,
                y: 150.0 + i as f32 * font_size * 1.5,
            },
            size: font_size,
            color: Color(0x000000ff),
            glyphs: shaped.glyphs,
        });
    }
    DisplayList { items }
}

fn main() {
    let options = match options::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}\n{}", options::USAGE);
            std::process::exit(2);
        }
    };
    let doc = if options.fixed {
        let s = shaper();
        let list = fixed_display_list(&s, options.font_size);
        Doc::Fixed(s, list)
    } else {
        let text = if options.stress {
            stress::generate(10_000)
        } else {
            stress::SAMPLE.to_string()
        };
        Doc::Editor(Box::new(Editor::new(shaper(), &text, options.font_size)))
    };

    gpui_platform::application().run(move |cx: &mut App| {
        cx.bind_keys(view::key_bindings());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(900.0), px(700.0)), cx);
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Editor".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(window_options, move |window, cx| {
            let view = cx.new(|cx| DocumentView::new(doc, options, cx));
            window.focus(&view.focus_handle(cx), cx);
            view
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_list_has_every_item_kind() {
        let list = fixed_display_list(&FakeShaper, 18.0);
        assert!(list.items.iter().any(|i| matches!(i, Item::Rect { .. })));
        assert!(list.items.iter().any(|i| matches!(i, Item::Line { .. })));
        let runs = list
            .items
            .iter()
            .filter(|i| matches!(i, Item::Glyphs { .. }))
            .count();
        assert_eq!(runs, stress::SAMPLE.lines().count());
    }
}
