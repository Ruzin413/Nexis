//! What a window needs on Linux and not on Windows.

use std::borrow::Cow;
use std::os::unix::process::CommandExt;
use std::process::Command;

use gpui::App;

/// The name of the `.desktop` file: with it the desktop knows the icon.
pub const APP_ID: &str = "nexis";

/// Where Vulkan is told its drivers, by its newer and its older versions.
pub const DRIVERS: [&str; 2] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"];

fn is_set(variable: &str) -> bool {
    std::env::var_os(variable).is_some_and(|v| !v.is_empty())
}

/// Before anything of a window is made: sees that there is a screen, and
/// begins anew with other settings for a computer without a graphics card.
pub fn prepare(attempt: u32) {
    // Without one GPUI goes on with windows that nobody sees.
    if !["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .into_iter()
        .any(is_set)
    {
        crate::crash::no_screen();
    }
    // The Vulkan that Mesa 23.2 has for such computers, as in Ubuntu 22.04,
    // shows a black window; its OpenGL is right. No drivers for the one leave
    // the other. When that one is not there, the next try takes what there is.
    // On Wayland both are the other way round.
    let wayland = is_set("WAYLAND_DISPLAY") || is_set("WAYLAND_SOCKET");
    if attempt > 1 || wayland || has_graphics_card() || DRIVERS.into_iter().any(is_set) {
        return;
    }
    if let Ok(program) = std::env::current_exe() {
        // Comes back only when it fails; then this start goes on.
        let _ = Command::new(program)
            .args(std::env::args_os().skip(1))
            .envs(DRIVERS.map(|name| (name, "/dev/null")))
            .exec();
    }
}

fn has_graphics_card() -> bool {
    // Those of NVIDIA do not always show up in the first folder.
    let drawing = std::fs::read_dir("/dev/dri").into_iter().flatten();
    drawing
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        || std::path::Path::new("/dev/nvidiactl").exists()
}

/// The app's own letters under the name of those of Windows, unless it has
/// them: the ribbon is made for their width, and GPUI ends the program when
/// it finds none of the few fonts it knows.
pub fn letters(cx: &App) {
    let text = cx.text_system();
    if text.all_font_names().iter().any(|n| n == "Segoe UI") {
        return;
    }
    let Ok(store) = ed_text::FontStore::bundled() else {
        return;
    };
    let mine = ed_text::BUNDLED.iter().enumerate();
    let mine = mine.filter(|(_, f)| f.family == "Carlito");
    let renamed = mine.filter_map(|(i, _)| {
        let font = ed_text::FontId(u32::try_from(i).ok()?);
        store.renamed(font, "Segoe UI").map(Cow::Owned)
    });
    if let Err(e) = text.add_fonts(renamed.collect()) {
        eprintln!("the letters of the app cannot be used: {e}");
    }
}
