//! New documents: the package around an empty body, and a model with the
//! usual styles and lists.
//!
//! Text is set in Carlito, which the editor bundles, and the font table
//! names Calibri as its substitute with Calibri's PANOSE and signature, so
//! Word on a machine without Carlito picks the metric-compatible Calibri and
//! lines break in the same places. Devanagari is set in Noto Sans
//! Devanagari, with Nirmala UI as its substitute; those two are not metric
//! compatible, so there the substitution is only for looks.
//!
//! Styles refer to the theme for fonts and colours, so that another theme
//! changes them.

use ed_model::doc::{Block, Container, Doc, PageSetup, Paragraph, Theme, ThemeFonts};
use ed_opc::{Package, Relationship};

use crate::props::W;
use crate::{Error, MAIN_CT, REL_BASE, STYLES_CT, numbering, styles, theme};

const DOCUMENT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr></w:body></w:document>"#;

const SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:zoom w:percent="100"/><w:defaultTabStop w:val="720"/><w:characterSpacingControl w:val="doNotCompress"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#;

const FONTS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:fonts xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:font w:name="Carlito"><w:altName w:val="Calibri"/><w:panose1 w:val="020F0502020204030204"/><w:charset w:val="00"/><w:family w:val="swiss"/><w:pitch w:val="variable"/><w:sig w:usb0="E4002EFF" w:usb1="C000247B" w:usb2="00000009" w:usb3="00000000" w:csb0="000001FF" w:csb1="00000000"/></w:font><w:font w:name="Noto Sans Devanagari"><w:altName w:val="Nirmala UI"/><w:panose1 w:val="020B0502040504020204"/><w:charset w:val="00"/><w:family w:val="swiss"/><w:pitch w:val="variable"/></w:font><w:font w:name="Symbol"><w:panose1 w:val="05050102010706020507"/><w:charset w:val="02"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font></w:fonts>"#;

const CORE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"></cp:coreProperties>"#;

const APP: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"></Properties>"#;

/// The styles of a new document, read into the model by [`blank`].
const STYLES: &str = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi" w:eastAsiaTheme="minorHAnsi" w:cstheme="minorBidi"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="hi-IN"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="10"/><w:qFormat/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:spacing w:val="-10"/><w:kern w:val="28"/><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="0"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:unhideWhenUsed/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="40" w:after="0"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:unhideWhenUsed/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="40" w:after="0"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:color w:val="1F3763" w:themeColor="accent1" w:themeShade="7F"/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="ListBullet"><w:name w:val="List Bullet"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:qFormat/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:contextualSpacing/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="ListNumber"><w:name w:val="List Number"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:qFormat/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr><w:contextualSpacing/></w:pPr></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:rPr><w:color w:val="0563C1" w:themeColor="hyperlink"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#;

/// Bullets (list 1) and numbers (list 2), nine levels each.
fn numbering_xml() -> String {
    let bullets = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
    let numbers = [("decimal", "."), ("lowerLetter", ")"), ("lowerRoman", ".")];
    let level = |i: usize, fmt: &str, text: &str| {
        let left = 720 * (i + 1);
        format!(
            r#"<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr></w:lvl>"#
        )
    };
    let mut s = String::from(
        r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/>"#,
    );
    for i in 0..9 {
        s.push_str(&level(i, "bullet", bullets[i % 3]));
    }
    s.push_str(r#"</w:abstractNum><w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="hybridMultilevel"/>"#);
    for i in 0..9 {
        let (fmt, end) = numbers[i % 3];
        s.push_str(&level(i, fmt, &format!("%{}{end}", i + 1)));
    }
    s.push_str(r#"</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#);
    s
}

/// Office's colours with the fonts that Nexis brings along.
fn theme() -> Theme {
    let fonts = ThemeFonts {
        latin: "Carlito".into(),
        cs: "Noto Sans Devanagari".into(),
        ..ThemeFonts::default()
    };
    Theme {
        major: fonts.clone(),
        minor: fonts,
        font_name: "Nexis".into(),
        ..Theme::default()
    }
}

/// A new document: one empty paragraph, A4 pages, and the styles Normal,
/// Title, Heading 1 to 3, List Bullet, List Number and Hyperlink.
pub fn blank() -> Doc {
    let w = W("w".into());
    let mut doc = Doc::default();
    let (defaults, styles) = styles::read(STYLES, &w, "styles").expect("the built-in styles parse");
    doc.theme = theme();
    doc.defaults = defaults;
    doc.styles = styles;
    doc.numbering =
        numbering::read(&numbering_xml(), &w, "numbering").expect("the built-in lists parse");
    doc.page = PageSetup::a4();
    // As the settings below say.
    doc.compat_mode = Some(15);
    doc.append(Container::Body, Block::Paragraph(Paragraph::default()))
        .expect("an empty paragraph fits");
    doc
}

/// The package of a new document, with an empty body and no styles.
pub(crate) fn package() -> Result<Package, Error> {
    let mut p = Package::new();
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml.";
    p.set_part("/word/document.xml", MAIN_CT, DOCUMENT)?;
    p.set_part("/word/styles.xml", STYLES_CT, styles::EMPTY)?;
    p.set_part(
        "/word/theme/theme1.xml",
        theme::THEME_CT,
        theme::new(&theme()),
    )?;
    p.set_part("/word/settings.xml", &format!("{ct}settings+xml"), SETTINGS)?;
    p.set_part("/word/fontTable.xml", &format!("{ct}fontTable+xml"), FONTS)?;
    p.set_part(
        "/docProps/core.xml",
        "application/vnd.openxmlformats-package.core-properties+xml",
        CORE,
    )?;
    p.set_part(
        "/docProps/app.xml",
        "application/vnd.openxmlformats-officedocument.extended-properties+xml",
        APP,
    )?;
    let rel = |id: &str, kind: String, target: &str| Relationship {
        id: id.into(),
        rel_type: kind,
        target: target.into(),
        external: false,
    };
    p.add_relationship(
        None,
        rel(
            "rId1",
            format!("{REL_BASE}officeDocument"),
            "word/document.xml",
        ),
    )?;
    p.add_relationship(
        None,
        rel(
            "rId2",
            "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"
                .into(),
            "docProps/core.xml",
        ),
    )?;
    p.add_relationship(
        None,
        rel(
            "rId3",
            format!("{REL_BASE}extended-properties"),
            "docProps/app.xml",
        ),
    )?;
    let main = Some("/word/document.xml");
    p.add_relationship(main, rel("rId1", format!("{REL_BASE}styles"), "styles.xml"))?;
    p.add_relationship(
        main,
        rel("rId2", format!("{REL_BASE}settings"), "settings.xml"),
    )?;
    p.add_relationship(
        main,
        rel("rId3", format!("{REL_BASE}fontTable"), "fontTable.xml"),
    )?;
    p.add_relationship(
        main,
        rel("rId4", format!("{REL_BASE}theme"), "theme/theme1.xml"),
    )?;
    Ok(p)
}
