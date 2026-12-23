//! How the system decides that two paths name the same file.

/// The key under which two paths are one file. NTFS compares names through a
/// table that maps each UTF-16 unit to its simple upper case, so this does the
/// same per character: letters beyond ASCII fold too, a letter whose upper
/// case is more than one character (ß) stays as it is, and so does anything
/// outside the Basic Multilingual Plane.
#[cfg(windows)]
pub(crate) fn path_key(path: &str) -> String {
    path.chars().map(fold).collect()
}

/// The key under which two paths are one file: `a.docx` and `A.docx` are two.
#[cfg(not(windows))]
pub(crate) fn path_key(path: &str) -> String {
    path.to_owned()
}

#[cfg(windows)]
fn fold(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) if u32::from(c) <= 0xFFFF && u32::from(u) <= 0xFFFF => u,
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::path_key;

    // Only Windows takes names that differ in case for one file.
    #[cfg(windows)]
    #[test]
    fn folds_like_windows() {
        assert_eq!(path_key(r"c:\docs\a.docx"), r"C:\DOCS\A.DOCX");
        assert_eq!(path_key("ärzte"), "ÄRZTE");
        assert_eq!(path_key("straße"), "STRAßE");
        assert_eq!(path_key("रिपोर्ट"), "रिपोर्ट");
        // Deseret is outside the BMP; NTFS leaves it alone.
        assert_eq!(path_key("\u{10428}"), "\u{10428}");
    }

    #[cfg(not(windows))]
    #[test]
    fn names_that_differ_in_case_are_two_files() {
        assert_ne!(
            path_key("/home/a/Report.docx"),
            path_key("/home/a/report.docx")
        );
        assert_eq!(path_key("/home/a/रिपोर्ट.docx"), "/home/a/रिपोर्ट.docx");
    }
}
