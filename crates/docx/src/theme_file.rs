//! Themes in files of their own (.thmx), and in documents of all kinds.

use ed_model::doc::Theme;
use ed_opc::{Package, Relationship};

use crate::theme::{self, THEME_CT};
use crate::{Error, REL_BASE, xml};

const MANAGER: &str = "/theme/theme/themeManager.xml";
const MANAGER_CT: &str = "application/vnd.openxmlformats-officedocument.themeManager+xml";
const PART: &str = "/theme/theme/theme1.xml";

/// The theme of a .thmx, .docx, .pptx or .xlsx file.
pub fn read_theme(bytes: &[u8]) -> Result<Theme, Error> {
    let package = Package::open(bytes)?;
    // A file for PowerPoint has variants of the theme beside it.
    let first = package
        .part_names()
        .into_iter()
        .filter(|n| package.content_type(n) == Some(THEME_CT))
        .filter(|n| !n.to_ascii_lowercase().starts_with("/themevariants/"))
        .min_by_key(|n| (n.len(), n.to_string()));
    let name = first.ok_or(Error::Missing("theme"))?;
    let text = xml::utf8(package.part(name).unwrap_or_default(), name)?;
    theme::read(text, name)
}

/// The .thmx file of a theme.
pub fn write_theme(theme: &Theme) -> Result<Vec<u8>, Error> {
    let relation = |kind: &str, target: &str| Relationship {
        id: "rId1".into(),
        rel_type: format!("{REL_BASE}{kind}"),
        target: target.into(),
        external: false,
    };
    let manager = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<a:themeManager xmlns:a=\"{}\"/>",
        crate::drawing::A_NS
    );
    let mut package = Package::new();
    package.set_part(MANAGER, MANAGER_CT, manager.into_bytes())?;
    package.set_part(PART, THEME_CT, theme::new(theme).into_bytes())?;
    package.add_relationship(None, relation("officeDocument", &MANAGER[1..]))?;
    package.add_relationship(Some(MANAGER), relation("theme", "theme1.xml"))?;
    package.save().map_err(Error::from)
}
