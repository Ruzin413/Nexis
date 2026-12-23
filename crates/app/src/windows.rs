//! Another window on the workbook that is open.

use ed_ui::{Kind, SheetCommand, Shell};
use gpui::{
    App, AppContext, Entity, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions,
    point, px,
};

use crate::files::window::Files;
use crate::sheet::SheetPane;

/// How far a new window is from the one it comes from.
const ASIDE: f32 = 32.;

/// Opens one more window on the workbook.
pub fn open(files: &WeakEntity<Files>, from: &Window, cx: &mut App) {
    let Some(files) = files.upgrade() else { return };
    let mut bounds = match from.window_bounds() {
        WindowBounds::Windowed(b) | WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => b,
    };
    bounds.origin = bounds.origin + point(px(ASIDE), px(ASIDE));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Nexis".into()),
            ..Default::default()
        }),
        app_id: crate::app_id(),
        // Tests have windows nobody sees.
        show: !cfg!(test),
        focus: !cfg!(test),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let (view, pages) = files.read(cx).pages();
        let pane = cx.new(|cx| SheetPane::of(view, cx).in_window(window));
        let shell = crate::make_shell(Some(Kind::Excel), pages, &pane, window, cx);
        shell.update(cx, |shell, cx| shell.without_chat(cx));
        files.update(cx, |f, cx| f.add_window(shell.clone(), window, cx));
        tell(&shell, &pane, cx);
        let closing = files.downgrade();
        ed_ui::frame::on_close(window, cx, move |window, cx| {
            closing
                .update(cx, |files, cx| files.should_close(window, cx))
                .unwrap_or(true)
        });
        shell.update(cx, |shell, _| shell.keep(files.clone().into()));
        shell
    });
    crate::end_without_a_window(opened, cx);
}

/// The ribbon of a window follows its sheet, and the sheet the ribbon.
pub fn wire_sheet(shell: &Entity<Shell>, pane: &Entity<SheetPane>, cx: &mut App) {
    let weak = shell.downgrade();
    cx.observe(pane, move |pane, cx| {
        if let Some(shell) = weak.upgrade() {
            tell(&shell, &pane, cx);
        }
    })
    .detach();
    let cells = pane.downgrade();
    cx.subscribe(shell, move |_, command: &SheetCommand, cx| {
        let _ = cells.update(cx, |s, cx| s.command(command.clone(), cx));
    })
    .detach();
}

/// What the ribbon and the status bar show of the sheet.
fn tell(shell: &Entity<Shell>, pane: &Entity<SheetPane>, cx: &mut App) {
    pane.update(cx, |p, cx| p.turn(cx));
    let read = pane.read(cx);
    let (state, status, format) = (read.edit_state(cx), read.status(cx), read.format_state(cx));
    pane.update(cx, |p, cx| p.turn_back(cx));
    shell.update(cx, |shell, cx| {
        shell.set_sheet_state(state, cx);
        shell.set_sheet_format(format, cx);
        shell.set_sheet_status(status, cx);
    });
}
