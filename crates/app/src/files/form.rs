//! Office files as templates and back: a .potx differs from a .pptx in one
//! word of its list of parts.

use std::path::Path;

use ed_opc::{Package, resolve_target};
use ed_ui::Kind;

/// The kind of a template by its name, also of one with macros.
pub fn template_kind(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "dotx" | "dotm" => Some(Kind::Word),
        "xltx" | "xltm" => Some(Kind::Excel),
        "potx" | "potm" => Some(Kind::Presentation),
        _ => None,
    }
}

/// The extension templates are saved with.
pub fn template_ext(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Word => Some("dotx"),
        Kind::Excel => Some("xltx"),
        Kind::Presentation => Some("potx"),
        Kind::Pdf => None,
    }
}

/// The type of the main part: of a template, or of an ordinary file.
fn type_of(old: &str, template: bool) -> Option<String> {
    let (words, ordinary) = if old.contains("word") {
        ("wordprocessingml", "document")
    } else if old.contains("excel") || old.contains("spreadsheetml") {
        ("spreadsheetml", "sheet")
    } else if old.contains("powerpoint") || old.contains("presentationml") {
        ("presentationml", "presentation")
    } else {
        return None;
    };
    let form = if template { "template" } else { ordinary };
    Some(format!(
        "application/vnd.openxmlformats-officedocument.{words}.{form}.main+xml"
    ))
}

/// The same file as a template or as an ordinary one. Macros that came with
/// it are left out: neither may have them, and Nexis does not run them.
pub fn converted(bytes: &[u8], template: bool) -> Result<Vec<u8>, String> {
    let text = |e: ed_opc::Error| e.to_string();
    let mut package = Package::open(bytes).map_err(text)?;
    let main = package.relationships(None).map_err(text)?;
    let main = main
        .iter()
        .find(|r| !r.external && r.rel_type.ends_with("/officeDocument"))
        .and_then(|r| resolve_target(None, &r.target).ok())
        .ok_or("It has no main part.")?;
    let old = package.content_type(&main).unwrap_or_default();
    let new = type_of(old, template).ok_or("It is not a file of Office.")?;
    if old == new {
        return Ok(bytes.to_vec());
    }
    for r in package.relationships(Some(&main)).map_err(text)? {
        if r.rel_type.ends_with("/vbaProject") {
            if let Ok(part) = resolve_target(Some(&main), &r.target) {
                package.remove_part(&ed_opc::rels_part_name(Some(&part)));
                package.remove_part(&part);
            }
            package
                .remove_relationship(Some(&main), &r.id)
                .map_err(text)?;
        }
    }
    let part = package.part(&main).unwrap_or_default().to_vec();
    package.set_part(&main, &new, part).map_err(text)?;
    package.save().map_err(text)
}

/// What goes into the file at `path`: a template when it is called so.
pub fn for_path(bytes: Vec<u8>, path: &Path) -> Result<Vec<u8>, String> {
    match template_kind(path) {
        Some(_) => converted(&bytes, true),
        None => Ok(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main_type(bytes: &[u8]) -> String {
        let p = Package::open(bytes).unwrap();
        let rels = p.relationships(None).unwrap();
        let main = rels
            .iter()
            .find(|r| r.rel_type.ends_with("/officeDocument"));
        let main = resolve_target(None, &main.unwrap().target).unwrap();
        p.content_type(&main).unwrap().to_owned()
    }

    #[test]
    fn all_three_kinds_become_templates_and_back() {
        let files: [(&[u8], &str); 3] = [
            (
                include_bytes!("../../../docx/tests/data/word.docx"),
                "wordprocessingml",
            ),
            (
                include_bytes!("../../../xlsx/tests/data/excel.xlsx"),
                "spreadsheetml",
            ),
            (
                include_bytes!("../../../pptx/tests/data/powerpoint.pptx"),
                "presentationml",
            ),
        ];
        for (bytes, words) in files {
            let before = main_type(bytes);
            let template = converted(bytes, true).unwrap();
            assert_eq!(
                main_type(&template),
                format!("application/vnd.openxmlformats-officedocument.{words}.template.main+xml")
            );
            let back = converted(&template, false).unwrap();
            assert_eq!(main_type(&back), before);
            // Nothing else has changed.
            let parts = |b: &[u8]| {
                let p = Package::open(b).unwrap();
                let names = p
                    .part_names()
                    .into_iter()
                    .filter(|n| !n.contains("Content_Types"));
                names
                    .map(|n| (n.to_owned(), p.part(n).unwrap().to_vec()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(parts(&back), parts(bytes));
            assert_eq!(converted(bytes, false).unwrap(), bytes);
        }
    }

    #[test]
    fn macros_are_left_out() {
        let main = "/ppt/presentation.xml";
        let mut p =
            Package::open(include_bytes!("../../../pptx/tests/data/powerpoint.pptx")).unwrap();
        let text = p.part(main).unwrap().to_vec();
        let kind = "application/vnd.ms-powerpoint.template.macroEnabled.main+xml";
        p.set_part(main, kind, text).unwrap();
        p.set_part(
            "/ppt/vbaProject.bin",
            "application/vnd.ms-office.vbaProject",
            *b"x",
        )
        .unwrap();
        let id = p.unused_relationship_id(Some(main)).unwrap();
        let link = ed_opc::Relationship {
            id,
            rel_type: "http://schemas.microsoft.com/office/2006/relationships/vbaProject".into(),
            target: "vbaProject.bin".into(),
            external: false,
        };
        p.add_relationship(Some(main), link).unwrap();
        let plain = converted(&p.save().unwrap(), false).unwrap();
        assert!(main_type(&plain).ends_with("presentation.main+xml"));
        let p = Package::open(&plain).unwrap();
        assert!(p.part("/ppt/vbaProject.bin").is_none());
        assert!(ed_pptx::open(&plain).is_ok());
    }

    #[test]
    fn names_say_the_kind() {
        let kind = |n: &str| template_kind(Path::new(n));
        assert_eq!(kind("a.POTX"), Some(Kind::Presentation));
        assert_eq!(kind("a.dotm"), Some(Kind::Word));
        assert_eq!(kind("a.xltx"), Some(Kind::Excel));
        assert_eq!(kind("a.pptx"), None);
        assert!(converted(b"no zip", true).is_err());
        assert_eq!(for_path(vec![1, 2], Path::new("a.pptx")).unwrap(), [1, 2]);
    }
}
