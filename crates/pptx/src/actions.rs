//! Links to files as they are written in a package.

/// What follows a link to a file in PowerPoint: a file of its own, or
/// another presentation.
const FILE: [&str; 2] = ["ppaction://hlinkfile", "ppaction://hlinkpres"];

pub(crate) const OPEN_FILE: &str = FILE[0];

pub(crate) fn opens_file(action: &str) -> bool {
    FILE.iter().any(|f| action.starts_with(f))
}

/// The path as the user knows it, from the target of a relationship.
pub(crate) fn path_of(target: &str) -> String {
    let path = target.strip_prefix("file:///").unwrap_or(target);
    let mut out = Vec::with_capacity(path.len());
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let digits = path.get(i + 1..i + 3).filter(|_| bytes[i] == b'%');
        match digits.and_then(|d| u8::from_str_radix(d, 16).ok()) {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| path.to_string())
}

/// The target of a relationship to a file.
pub(crate) fn target_of(path: &str) -> String {
    let full = path.starts_with("\\\\") || path.as_bytes().get(1) == Some(&b':');
    let mut out = String::from(if full { "file:///" } else { "" });
    for c in path.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use ed_model::history::Document;
    use ed_model::slide_ops::SlideOp;
    use ed_model::slides::{LinkTarget, ShapeLink};
    use proptest::prelude::*;

    use super::*;
    use crate::look_tests::check_package;
    use crate::{blank, open};

    #[test]
    fn paths_are_written_as_powerpoint_writes_them() {
        for (path, target) in [
            (r"C:\My files\a.txt", r"file:///C:\My%20files\a.txt"),
            (
                r"\\server\100% #1.pdf",
                r"file:///\\server\100%25%20%231.pdf",
            ),
            ("notes.txt", "notes.txt"),
            (r"D:\योजना.docx", r"file:///D:\योजना.docx"),
        ] {
            assert_eq!(target_of(path), target);
            assert_eq!(path_of(target), path);
        }
        assert_eq!(path_of("%E0%A4%95%zz%"), "क%zz%");
    }

    #[test]
    fn a_shape_that_opens_a_file_survives_a_file() {
        let (mut p, file) = blank().unwrap();
        let slide = p.slide_ids()[0];
        let shape = p.slide(slide).unwrap().shapes[0].id;
        let link = ShapeLink {
            target: LinkTarget::File(r"C:\My files\योजना 1.txt".into()),
            tooltip: Some("Plan".into()),
        };
        p.apply(&SlideOp::SetLink {
            slide,
            shape,
            link: Some(link.clone()),
        })
        .unwrap();
        let bytes = file.save(&p).unwrap();
        check_package(&bytes);
        let (back, file) = open(&bytes).unwrap();
        let s = &back.slide(back.slide_ids()[0]).unwrap().shapes[0];
        assert_eq!(s.link, Some(link));
        assert_eq!(open(&file.save(&back).unwrap()).unwrap().0, back);
    }

    proptest! {
        #[test]
        fn any_path_comes_back(path in "[ -~क-ह]{0,20}", junk in "\\PC{0,20}") {
            prop_assume!(!path.starts_with("file:///"));
            prop_assert_eq!(path_of(&target_of(&path)), path);
            let _ = path_of(&junk);
        }
    }
}
