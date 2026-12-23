//! What a file says about its fonts: how those look that a PC may not have,
//! and the fonts it brings along. Saving leaves both as they are.

use crate::{DocxFile, xml};
use ed_opc::resolve_target;

/// More than Word writes. Each may be a large file.
const MAX_FONTS: usize = 256;

/// What the font table has about one font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontInfo {
    pub name: String,
    /// Other names it is known by.
    pub other_names: Vec<String>,
    /// `roman`, `swiss`, `modern`, `script`, `decorative` or `auto`.
    pub kind: String,
    pub fixed_width: bool,
    /// It has signs instead of letters.
    pub symbol: bool,
    pub panose: Option<[u8; 10]>,
    pub embedded: Vec<EmbeddedFont>,
}

/// A font inside the file.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddedFont {
    pub bold: bool,
    pub italic: bool,
    /// The part with the font, for [`DocxFile::embedded_font`].
    part: String,
    key: [u8; 16],
}

impl DocxFile {
    /// The fonts in the font table. Damaged entries are left out.
    pub fn fonts(&self) -> Vec<FontInfo> {
        self.font_table().unwrap_or_default()
    }

    /// The bytes of a font in the file, as the file of a font has them.
    pub fn embedded_font(&self, font: &EmbeddedFont) -> Option<Vec<u8>> {
        let mut data = self.package.part(&font.part)?.to_vec();
        // The first 32 bytes are mixed with the key.
        for (i, b) in data.iter_mut().take(32).enumerate() {
            *b ^= font.key[i % 16];
        }
        Some(data)
    }

    fn font_table(&self) -> Option<Vec<FontInfo>> {
        let rels = self.package.relationships(Some(&self.main.part)).ok()?;
        let rel = rels
            .iter()
            .find(|r| !r.external && r.rel_type.ends_with("/fontTable"))?;
        let part = resolve_target(Some(&self.main.part), &rel.target).ok()?;
        let text = xml::utf8(self.package.part(&part)?, &part).ok()?;
        let rels = self.package.relationships(Some(&part)).unwrap_or_default();
        let root = xml::root(text, &part).ok()?;
        let fonts = xml::children(text, &root, &part).ok()?;
        let read = |node: &xml::Node| {
            let mut font = FontInfo {
                name: xml::attr(text, node, "name")?,
                ..FontInfo::default()
            };
            for child in xml::children(text, node, &part).ok()? {
                let value = || xml::attr(text, &child, "val").unwrap_or_default();
                match child.local.as_str() {
                    "altName" => {
                        let names = value();
                        let names = names.split([';', ',']).map(str::trim);
                        let names = names.filter(|n| !n.is_empty()).map(str::to_owned);
                        font.other_names.extend(names);
                    }
                    "family" => font.kind = value(),
                    "charset" => font.symbol = value() == "02",
                    "pitch" => font.fixed_width = value() == "fixed",
                    "panose1" => font.panose = hex(&value()),
                    "embedRegular" | "embedBold" | "embedItalic" | "embedBoldItalic" => {
                        let id = xml::attr(text, &child, "id").unwrap_or_default();
                        let key = xml::attr(text, &child, "fontKey").unwrap_or_default();
                        let rel = rels.iter().find(|r| !r.external && r.id == id);
                        let to = rel.and_then(|r| resolve_target(Some(&part), &r.target).ok());
                        if let (Some(to), Some(key)) = (to, font_key(&key)) {
                            font.embedded.push(EmbeddedFont {
                                bold: child.local.contains("Bold"),
                                italic: child.local.contains("Italic"),
                                part: to,
                                key,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Some(font)
        };
        let fonts = fonts.iter().filter(|n| n.local == "font");
        Some(fonts.take(MAX_FONTS).filter_map(read).collect())
    }
}

fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` read from its end. Without a key
/// the font is there as it is.
fn font_key(text: &str) -> Option<[u8; 16]> {
    if text.is_empty() {
        return Some([0; 16]);
    }
    let digits: String = text.chars().filter(char::is_ascii_hexdigit).collect();
    let mut key: [u8; 16] = hex(&digits)?;
    key.reverse();
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn with(table: &str, font: &[u8]) -> DocxFile {
        let mut file = DocxFile::new().unwrap();
        let w = crate::W_NS;
        let r = crate::REL_NS;
        let ct = "application/vnd.openxmlformats-officedocument";
        let xml = format!(r#"<w:fonts xmlns:w="{w}" xmlns:r="{r}">{table}</w:fonts>"#);
        let p = &mut file.package;
        let kind = format!("{ct}.wordprocessingml.fontTable+xml");
        p.set_part("/word/fontTable.xml", &kind, xml).unwrap();
        let kind = format!("{ct}.obfuscatedFont");
        p.set_part("/word/fonts/font1.odttf", &kind, font.to_vec())
            .unwrap();
        let rels = format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{r}/font" Target="fonts/font1.odttf"/></Relationships>"#
        );
        let kind = "application/vnd.openxmlformats-package.relationships+xml";
        p.set_part("/word/_rels/fontTable.xml.rels", kind, rels)
            .unwrap();
        file
    }

    /// The key is read from its last pair of digits, and used twice, for the
    /// first 32 bytes (ISO/IEC 29500-4, font embedding).
    #[test]
    fn a_font_in_the_file_is_read() {
        let mut mixed = vec![0u8; 40];
        mixed[0] = 0x73;
        mixed[15] = 0x1D;
        mixed[16] = 0x73;
        let file = with(
            r#"<w:font w:name="Own"><w:altName w:val="Mine; Ours"/><w:panose1 w:val="020F0502020204030204"/><w:family w:val="swiss"/><w:pitch w:val="fixed"/><w:embedBold r:id="rId1" w:fontKey="{1DB1C4C3-2A8E-4B7F-9C0D-0A1B2C3D4E73}"/></w:font><w:font w:name="Plain"/>"#,
            &mixed,
        );
        let fonts = file.fonts();
        assert_eq!(fonts.len(), 2);
        let own = &fonts[0];
        assert_eq!(own.other_names, ["Mine", "Ours"]);
        assert_eq!((own.kind.as_str(), own.fixed_width), ("swiss", true));
        assert_eq!(own.panose, Some([2, 15, 5, 2, 2, 2, 4, 3, 2, 4]));
        let [font] = &own.embedded[..] else { panic!() };
        assert!(font.bold && !font.italic);
        let data = file.embedded_font(font).unwrap();
        assert_eq!((data[0], data[15], data[16]), (0, 0, 0));
        assert_eq!((data[1], data[31], data[32]), (0x4E, 0x1D, 0));
        assert!(fonts[1].embedded.is_empty());
    }

    proptest! {
        #[test]
        fn damaged_font_tables_never_panic(
            text in r#"(<w:(font|embedBold|panose1|altName) (w:name|w:val|r:id|w:fontKey)="[^<&"]{0,40}"/?>|</w:font>|.){0,8}"#
        ) {
            let _ = with(&text, &[1, 2, 3]).fonts();
        }
    }
}
