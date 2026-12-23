//! Two windows on one workbook, used one after the other with real keys.

use ed_model::sheet::CellValue;
use ed_ui::FileCommand;

use super::*;

const DONE: &str = "BOTH WINDOWS ARE RIGHT";

#[test]
fn two_windows_show_one_workbook() {
    let program = std::env::current_exe().expect("this program");
    let out = std::process::Command::new(program)
        .args(["--exact", "walk::several::in_a_process_of_its_own"])
        .args(["--ignored", "--nocapture", "--test-threads=1"])
        .env("NEXIS_WALK_KIND", "windows")
        .env("NEXIS_CLIPBOARD", "own")
        .output()
        .expect("it starts");
    let text = String::from_utf8_lossy(&out.stdout);
    let told = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains(DONE), "{text}\n{told}");
}

async fn press(window: AnyWindowHandle, keys: &[&'static str], cx: &mut AsyncApp) {
    for key in keys {
        let pressed = window.update(cx, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).expect("a key"), cx)
        });
        pressed.expect("the window is there");
        settle(window, cx).await;
    }
}

#[test]
#[ignore = "two_windows_show_one_workbook starts it"]
fn in_a_process_of_its_own() {
    if std::env::var("NEXIS_WALK_KIND").as_deref() != Ok("windows") {
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        std::process::exit(1);
    }));
    hidden(async |parts, first, cx| two_windows(parts, first, cx).await);
}

/// What a window shows: sheet, active cell and zoom.
fn seen(parts: &Parts, window: AnyWindowHandle, cx: &mut AsyncApp) -> (String, CellRef, f32) {
    let sheet = cx.update(|cx| parts.sheet.read(cx).view());
    cx.update(|cx| {
        sheet.update(cx, |s, _| {
            s.turn_to(window.window_id());
            let info = s.selection_info();
            let seen = (info.sheet_name, info.active, s.zoom());
            s.back_to_front();
            seen
        })
    })
}

fn number(parts: &Parts, sheet: usize, at: CellRef, cx: &mut AsyncApp) -> Option<CellValue> {
    cx.update(|cx| {
        let sheet_view = parts.sheet.read(cx).view();
        let cell = sheet_view.read(cx).book().cell(sheet, at).cloned();
        cell.map(|c| c.value)
    })
}

async fn two_windows(parts: Parts, first: AnyWindowHandle, cx: &mut AsyncApp) {
    let at = |row, col| CellRef { row, col };
    let is = |n: f64| Some(CellValue::Number(n));
    let view = cx.update(|cx| parts.sheet.read(cx).view());
    let shown = first.update(cx, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.update_book(cx, |b| {
                b.add_sheet_at(1).expect("a sheet");
                b.add_sheet_at(2).expect("a sheet");
                for row in 0..6 {
                    let text = (row + 1).to_string();
                    b.enter(0, at(row, 0), &text).expect("a number");
                }
            })
        });
        parts
            .shell
            .update(cx, |s, cx| s.show_editor(Kind::Excel, window, cx));
    });
    shown.expect("the window is there");
    settle(first, cx).await;

    let asked = first.update(cx, |_, window, cx| {
        parts
            .files
            .update(cx, |f, cx| f.command(FileCommand::NewWindow, window, cx))
    });
    asked.expect("the window is there");
    let mut second = None;
    for _ in 0..200 {
        let all = cx.update(|cx| cx.windows());
        second = all.into_iter().find(|w| *w != first);
        if second.is_some() {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    let second = second.expect("a second window");
    cx.background_executor().spawn(async { set_size() }).await;
    settle(second, cx).await;
    let title =
        |parts: &Parts, cx: &mut AsyncApp| cx.update(|cx| parts.shell.read(cx).title().to_string());
    assert!(title(&parts, cx).contains(":1"), "{}", title(&parts, cx));

    // Alt alone, pressed and let go.
    for alt in [true, false] {
        let told = first.update(cx, |_, window, cx| {
            let modifiers = gpui::Modifiers {
                alt,
                ..Default::default()
            };
            let event = gpui::ModifiersChangedEvent {
                modifiers,
                ..Default::default()
            };
            window.dispatch_event(gpui::PlatformInput::ModifiersChanged(event), cx);
        });
        told.expect("the window is there");
        settle(first, cx).await;
    }
    assert!(cx.update(|cx| parts.shell.read(cx).shows_letters()));
    press(first, &["escape"], cx).await;

    // Each has its own place.
    press(second, &["down", "down"], cx).await;
    assert_eq!(seen(&parts, second, cx).1, at(2, 0));
    assert_eq!(seen(&parts, first, cx).1, at(0, 0));

    // What one types is there for both.
    press(second, &["4", "2", "enter"], cx).await;
    assert_eq!(number(&parts, 0, at(2, 0), cx), is(42.0));
    press(first, &["5", "enter"], cx).await;
    assert_eq!(number(&parts, 0, at(0, 0), cx), is(5.0));
    assert_eq!(seen(&parts, second, cx).1, at(3, 0));
    assert_eq!(seen(&parts, first, cx).1, at(1, 0));

    // One list to undo: the second takes back what the first did last.
    press(second, &["ctrl-z"], cx).await;
    assert_eq!(number(&parts, 0, at(0, 0), cx), is(1.0));
    assert_eq!(number(&parts, 0, at(2, 0), cx), is(42.0));
    // It goes to the cell that changed, as in Excel; the first stays.
    assert_eq!(seen(&parts, second, cx).1, at(0, 0));
    assert_eq!(seen(&parts, first, cx).1, at(1, 0));
    press(second, &["down", "down", "down"], cx).await;

    // What is being typed in one is entered when the other gets a key.
    press(second, &["9"], cx).await;
    press(first, &["up"], cx).await;
    assert_eq!(number(&parts, 0, at(3, 0), cx), is(9.0));

    // Rows and columns go in one while the other is in them.
    let one = |f: fn(&mut ed_grid::SheetView, &mut gpui::Context<ed_grid::SheetView>)| {
        let view = view.clone();
        move |cx: &mut AsyncApp| cx.update(|cx| view.update(cx, |v, cx| f(v, cx)))
    };
    one(|v, cx| v.delete_rows(cx))(cx);
    both(first, second, cx).await;
    assert_eq!(number(&parts, 0, at(1, 0), cx), is(42.0));
    assert_eq!(seen(&parts, second, cx).0, "Sheet1");
    press(second, &["right", "right"], cx).await;
    press(first, &["down"], cx).await;
    one(|v, cx| v.delete_cols(cx))(cx);
    both(first, second, cx).await;
    assert_eq!(number(&parts, 0, at(1, 0), cx), None);
    press(second, &["ctrl-z", "ctrl-z"], cx).await;
    assert_eq!(number(&parts, 0, at(2, 0), cx), is(42.0));

    // A sheet before the one of the other window, and that one itself.
    one(|v, cx| v.set_sheet(2, cx))(cx);
    assert_eq!(seen(&parts, second, cx).0, "Sheet3");
    assert_eq!(seen(&parts, first, cx).0, "Sheet1");
    press(first, &["up"], cx).await;
    one(|v, cx| {
        v.update_book(cx, |b| b.remove_sheet(1)).expect("it goes");
    })(cx);
    both(first, second, cx).await;
    assert_eq!(seen(&parts, second, cx).0, "Sheet3");
    one(|v, cx| {
        v.update_book(cx, |b| b.remove_sheet(1)).expect("it goes");
    })(cx);
    both(first, second, cx).await;
    assert_eq!(seen(&parts, second, cx).0, "Sheet1");
    press(first, &["ctrl-z", "ctrl-z"], cx).await;
    both(first, second, cx).await;

    // Each has its own zoom.
    press(second, &["down"], cx).await;
    one(|v, cx| v.set_zoom(150, cx))(cx);
    both(first, second, cx).await;
    assert_eq!(seen(&parts, second, cx).2, 1.5);
    assert_eq!(seen(&parts, first, cx).2, 1.0);

    // The second closes without a question, and the first goes on alone.
    let closed = second.update(cx, |_, window, cx| {
        let may = parts.files.update(cx, |f, cx| f.should_close(window, cx));
        window.remove_window();
        may
    });
    assert!(closed.expect("the window is there"));
    settle(first, cx).await;
    assert_eq!(cx.update(|cx| view.read(cx).window_count()), 1);
    assert!(!title(&parts, cx).contains(":1"), "{}", title(&parts, cx));
    press(first, &["8", "enter"], cx).await;
    // From A1, where its last Up led. Rows that came and went above did not
    // move it: a selection of Excel keeps its address too.
    let info = cx.update(|cx| view.read(cx).selection_info());
    assert_eq!((info.sheet_name.as_str(), info.active.row), ("Sheet1", 1));
    assert_eq!(number(&parts, 0, at(0, 0), cx), is(8.0));
    println!("{DONE}");
}

async fn both(first: AnyWindowHandle, second: AnyWindowHandle, cx: &mut AsyncApp) {
    settle(first, cx).await;
    settle(second, cx).await;
}
