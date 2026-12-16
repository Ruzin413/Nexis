//! The recent-file list as the start page and the File page show it.

use std::path::Path;

use ed_store::RecentFile;
use ed_ui::home::RecentRow;

use crate::ai::saved::ago;

/// How many recent files are listed.
pub const LIMIT: u32 = 12;

/// Rows for the list. `exists` says whether a file is still there.
pub fn rows(files: &[RecentFile], now: i64, exists: impl Fn(&Path) -> bool) -> Vec<RecentRow> {
    files
        .iter()
        .map(|f| {
            let path = Path::new(&f.path);
            RecentRow {
                path: f.path.clone().into(),
                name: path
                    .file_name()
                    .map_or_else(|| f.path.clone(), |n| n.to_string_lossy().into_owned())
                    .into(),
                folder: path
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .into(),
                when: ago(now, f.opened_at).into(),
                missing: !exists(path),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_show_name_folder_age_and_missing_files() {
        let now = 1_000_000_000;
        let files = [
            RecentFile {
                path: r"C:\काम\बजेट.xlsx".into(),
                opened_at: now - 5 * 60_000,
                pinned: false,
            },
            RecentFile {
                path: r"D:\gone\Old.xlsx".into(),
                opened_at: now - 3 * 86_400_000,
                pinned: false,
            },
        ];
        let rows = rows(&files, now, |p| !p.starts_with(r"D:\gone"));
        assert_eq!(rows[0].name.as_ref(), "बजेट.xlsx");
        assert_eq!(rows[0].folder.as_ref(), r"C:\काम");
        assert_eq!(rows[0].when.as_ref(), "5 min ago");
        assert!(!rows[0].missing);
        assert_eq!(rows[1].name.as_ref(), "Old.xlsx");
        assert_eq!(rows[1].when.as_ref(), "3 days ago");
        assert!(rows[1].missing);
    }
}
