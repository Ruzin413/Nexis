//! What the system does for the app: its dialogs for files, and opening links
//! and files with other programs. On Linux these are programs that may be
//! missing; then the user is told instead of nothing happening.

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui::{App, AsyncApp, PathPromptOptions, PromptLevel};

const NO_OPENER: &str = "This computer has no program that opens links and files for others. \
     It is called xdg-open and comes with the package xdg-utils.";

/// Asks for files or a folder. `None` when the user wanted none after all.
pub fn pick(
    options: PathPromptOptions,
    cx: &mut App,
) -> impl Future<Output = Option<Vec<PathBuf>>> + use<> {
    let asked = cx.prompt_for_paths(options);
    let mut cx = cx.to_async();
    async move { answered(asked.await.ok()?, &mut cx) }
}

/// Asks where to save.
pub fn pick_new(
    folder: &Path,
    name: Option<&str>,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let asked = cx.prompt_for_new_path(folder, name);
    let mut cx = cx.to_async();
    async move { answered(asked.await.ok()?, &mut cx) }
}

fn answered<T>(answer: gpui::Result<Option<T>>, cx: &mut AsyncApp) -> Option<T> {
    match answer {
        Ok(picked) => picked,
        Err(why) => {
            // The dialogs of Windows are always there.
            if cfg!(not(windows)) {
                let title = "The dialog to choose a file did not work";
                cx.update(|cx| say(title, &no_dialog(&why), cx));
            }
            None
        }
    }
}

/// Why a dialog for files did not come, in words for the user.
pub fn no_dialog(why: &dyn std::fmt::Display) -> String {
    if cfg!(target_os = "linux") {
        // What the system says here is only of use to programmers.
        eprintln!("no dialog for files: {why:#}");
        return "Your desktop did not show it. The package xdg-desktop-portal \
                may be missing, or the part of it for your desktop."
            .into();
    }
    why.to_string()
}

/// Opens a link with the browser or the mail program.
pub fn open_url(url: &str, cx: &mut App) {
    if cfg!(target_os = "linux") && !has_opener() {
        return say("The link cannot be opened", NO_OPENER, cx);
    }
    cx.open_url(url);
}

/// Opens a file with the program for its kind.
#[cfg(not(target_os = "linux"))]
pub fn open_file(path: &Path, cx: &mut App) {
    cx.open_with_system(path);
}

/// Opens a file with the program for its kind.
#[cfg(target_os = "linux")]
pub fn open_file(path: &Path, cx: &mut App) {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    const TITLE: &str = "The file cannot be opened";
    let started = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .spawn();
    let Ok(mut child) = started else {
        return say(TITLE, NO_OPENER, cx);
    };
    let name = path.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    cx.spawn(async move |cx| {
        // It fails soon or not at all; some desktops let it run as long as
        // the program it started.
        for _ in 0..50 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(end)) if !end.success() => {
                    let why = format!("This computer has no program for {name}.");
                    return cx.update(|cx| say(TITLE, &why, cx));
                }
                _ => return,
            }
        }
        std::thread::spawn(move || child.wait());
    })
    .detach();
}

/// Whether one of the programs GPUI opens links with is there.
fn has_opener() -> bool {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders).any(|dir| {
        ["xdg-open", "gio", "gnome-open", "kde-open", "wslview"]
            .iter()
            .any(|program| dir.join(program).is_file())
    })
}

/// A message in the window the user works in.
fn say(title: &str, detail: &str, cx: &mut App) {
    let window = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next());
    let Some(window) = window else { return };
    let (title, detail) = (title.to_owned(), detail.to_owned());
    // The window may be busy with the press that led here.
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            drop(window.prompt(PromptLevel::Warning, &title, Some(&detail), &["OK"], cx));
        });
    });
}
