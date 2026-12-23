//! The fonts a presentation brings along. Saving leaves them as they are.

use ed_opc::resolve_target;

use crate::{PptxFile, xml};

/// Each may be a large file.
const MAX_FONTS: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddedFont {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// The file of the font.
    pub data: Vec<u8>,
}

impl PptxFile {
    /// The fonts in the file that can be read: those that PowerPoint made
    /// smaller cannot yet.
    pub fn embedded_fonts(&self) -> Vec<EmbeddedFont> {
        // Most have none, and the part may be long.
        match self.xml.contains("embeddedFontLst") {
            true => self.read_fonts().unwrap_or_default(),
            false => Vec::new(),
        }
    }

    fn read_fonts(&self) -> Option<Vec<EmbeddedFont>> {
        let (text, part) = (self.xml.as_str(), self.main_part.as_str());
        let rels = self.package.relationships(Some(part)).ok()?;
        let root = xml::root(text, part).ok()?;
        let nodes = xml::children(text, &root, part).ok()?;
        let list = nodes.iter().find(|n| n.local == "embeddedFontLst")?;
        let mut out = Vec::new();
        for font in xml::children(text, list, part).ok()?.iter().take(MAX_FONTS) {
            let faces = xml::children(text, font, part).ok()?;
            let name = faces.iter().find(|n| n.local == "font");
            let Some(family) = name.and_then(|n| xml::attr(text, n, "typeface")) else {
                continue;
            };
            for face in &faces {
                let (bold, italic) = match face.local.as_str() {
                    "regular" => (false, false),
                    "bold" => (true, false),
                    "italic" => (false, true),
                    "boldItalic" => (true, true),
                    _ => continue,
                };
                let id = xml::attr(text, face, "id").unwrap_or_default();
                let rel = rels.iter().find(|r| !r.external && r.id == id);
                let to = rel.and_then(|r| resolve_target(Some(part), &r.target).ok());
                let data = to.and_then(|to| font_in(self.package.part(&to)?));
                if let Some(data) = data {
                    let family = family.clone();
                    out.push(EmbeddedFont {
                        family,
                        bold,
                        italic,
                        data,
                    });
                }
            }
        }
        Some(out)
    }
}

/// The font in an "Embedded OpenType" file, or the font itself as other
/// programs than PowerPoint write it.
fn font_in(file: &[u8]) -> Option<Vec<u8>> {
    const COMPRESSED: u32 = 0x4;
    const MIXED: u32 = 0x1000_0000;
    if file.starts_with(&[0, 1, 0, 0]) || file.starts_with(b"OTTO") || file.starts_with(b"true") {
        return Some(file.to_vec());
    }
    let number = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    if file.get(34..36)? != b"LP" {
        return None;
    }
    let (size, flags) = (number(4)? as usize, number(12)?);
    if flags & COMPRESSED != 0 {
        return None;
    }
    let start = file.len().checked_sub(size)?;
    let mix = if flags & MIXED != 0 { 0x50 } else { 0 };
    Some(file[start..].iter().map(|b| b ^ mix).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The head of an "Embedded OpenType" file as the W3C describes it, with
    /// a font of four bytes.
    fn eot(flags: u32, font: [u8; 4]) -> Vec<u8> {
        let mut file = vec![0; 100];
        file[..4].copy_from_slice(&104u32.to_le_bytes());
        file[4..8].copy_from_slice(&4u32.to_le_bytes());
        file[8..12].copy_from_slice(&0x0002_0001u32.to_le_bytes());
        file[12..16].copy_from_slice(&flags.to_le_bytes());
        file[34..36].copy_from_slice(&0x504Cu16.to_le_bytes());
        file.extend(font);
        file
    }

    #[test]
    fn a_font_is_taken_out_of_its_wrapping() {
        assert_eq!(font_in(&eot(0, [0, 1, 0, 0])).unwrap(), [0, 1, 0, 0]);
        let mixed = eot(0x1000_0000, [0x50, 0x51, 0x50, 0x50]);
        assert_eq!(font_in(&mixed).unwrap(), [0, 1, 0, 0]);
        assert_eq!(font_in(&eot(4, [1, 2, 3, 4])), None);
        assert_eq!(font_in(b"OTTO....").unwrap(), b"OTTO....");
    }

    #[test]
    fn fonts_are_listed_with_their_style() {
        let (_, mut file) = crate::blank().unwrap();
        let main = file.main_part.clone();
        let part = "/ppt/fonts/font1.fntdata";
        let package = &mut file.package;
        package
            .set_part(part, "application/x-fontdata", eot(0, [0, 1, 0, 0]))
            .unwrap();
        let id = package.unused_relationship_id(Some(&main)).unwrap();
        let font = ed_opc::Relationship {
            id: id.clone(),
            rel_type: format!("{}font", crate::REL_BASE),
            target: "fonts/font1.fntdata".into(),
            external: false,
        };
        package.add_relationship(Some(&main), font).unwrap();
        let list = format!(
            r#"<p:embeddedFontLst><p:embeddedFont><p:font typeface="Own Sans"/><p:bold r:id="{id}"/><p:italic r:id="none"/></p:embeddedFont></p:embeddedFontLst></p:presentation>"#
        );
        assert!(file.embedded_fonts().is_empty());
        file.xml = file.xml.replace("</p:presentation>", &list);
        let fonts = file.embedded_fonts();
        assert_eq!(fonts.len(), 1);
        assert_eq!(
            (fonts[0].family.as_str(), fonts[0].bold),
            ("Own Sans", true)
        );
        assert_eq!((fonts[0].italic, fonts[0].data.len()), (false, 4));
    }

    proptest! {
        #[test]
        fn damaged_fonts_never_panic(
            mut file in prop::collection::vec(any::<u8>(), 0..64),
            magic in any::<bool>(),
        ) {
            if magic && file.len() > 36 {
                file[34..36].copy_from_slice(b"LP");
            }
            let _ = font_in(&file);
        }
    }
}
