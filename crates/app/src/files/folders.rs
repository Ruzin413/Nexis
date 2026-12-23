//! The folders of the user, where the system says they are.

use std::path::PathBuf;

/// The folder that dialogs for saving begin in.
#[cfg(windows)]
pub fn documents() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"))
}

/// The folder that dialogs for saving begin in. Desktops of Linux name it in
/// the user's language and write down which one it is.
#[cfg(not(windows))]
pub fn documents() -> Option<PathBuf> {
    let home = home()?;
    let list = xdg("XDG_CONFIG_HOME", ".config")?.join("user-dirs.dirs");
    let named = std::fs::read_to_string(list)
        .ok()
        .and_then(|text| documents_in(&text, &home));
    let folder = named.unwrap_or_else(|| home.join("Documents"));
    Some(if folder.is_dir() { folder } else { home })
}

/// `XDG_DOCUMENTS_DIR="$HOME/कागजात"` out of the file of that name.
#[cfg(not(windows))]
fn documents_in(text: &str, home: &std::path::Path) -> Option<PathBuf> {
    let line = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_DOCUMENTS_DIR="))?;
    let path = line.trim().trim_matches('"');
    match path.strip_prefix("$HOME") {
        Some(below) => Some(home.join(below.trim_start_matches('/'))),
        None => Some(PathBuf::from(path)).filter(|p| p.is_absolute()),
    }
}

/// The folder of the user's name; reports of crashes leave it out.
pub fn home() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name)
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The folder a variable names, else this one below the user's.
#[cfg(not(windows))]
fn xdg(variable: &str, below: &str) -> Option<PathBuf> {
    let named = std::env::var_os(variable).map(PathBuf::from);
    named
        // As the rules for these variables have it.
        .filter(|p| p.is_absolute())
        .or_else(|| home().map(|h| h.join(below)))
}

/// Where programs keep their data for this user.
#[cfg(windows)]
pub fn data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Where programs keep their data for this user.
#[cfg(not(windows))]
pub fn data() -> Option<PathBuf> {
    xdg("XDG_DATA_HOME", ".local/share")
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn the_folder_for_documents_has_the_name_of_the_users_language() {
        let home = std::path::Path::new("/home/a");
        let at = |text| documents_in(text, home);
        let text = "# made by the desktop\nXDG_MUSIC_DIR=\"$HOME/m\"\nXDG_DOCUMENTS_DIR=\"$HOME/कागजात\"\n";
        assert_eq!(at(text), Some("/home/a/कागजात".into()));
        let other = "XDG_DOCUMENTS_DIR=\"/data/papers\"";
        assert_eq!(at(other), Some("/data/papers".into()));
        assert_eq!(at("XDG_DOCUMENTS_DIR=\"papers\""), None);
        assert_eq!(at(""), None);
    }
}
