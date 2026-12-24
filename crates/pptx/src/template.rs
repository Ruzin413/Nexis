//! New presentations: a 16:9 package with one master, a plain theme and
//! six layouts (Title, Title and Content, Section Header, Two Content,
//! Title Only, Blank), and a model with one title slide.
//!
//! Text is set in Calibri and titles in Calibri Light, as PowerPoint 2013 to
//! 2021 begin. Devanagari uses Nirmala UI, which Windows has.

use ed_model::history::Document;
use ed_model::slides::Presentation;
use ed_opc::{Package, Relationship};

use crate::{Error, PptxFile, REL_BASE, read};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
const CT: &str = "application/vnd.openxmlformats-officedocument.";

const W: i64 = 12_192_000;
const H: i64 = 6_858_000;

fn theme() -> String {
    // PowerPoint does not look at the entry for the script when a run asks for
    // the font of the theme: the font for complex scripts has to say it.
    let font = |name: &str, panose: &str| {
        format!(
            r#"<a:latin typeface="{name}" panose="{panose}"/><a:ea typeface=""/><a:cs typeface="Nirmala UI"/><a:font script="Deva" typeface="Nirmala UI"/>"#
        )
    };
    let major = font("Calibri Light", "020F0302020204030204");
    let minor = font("Calibri", "020F0502020204030204");
    let ln = |w: u32| {
        format!(
            r#"<a:ln w="{w}" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln>"#
        )
    };
    format!(
        r#"{DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Nexis"><a:themeElements><a:clrScheme name="Nexis"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Nexis"><a:majorFont>{major}</a:majorFont><a:minorFont>{minor}</a:minorFont></a:fontScheme><a:fmtScheme name="Nexis"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="50000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:shade val="80000"/></a:schemeClr></a:solidFill></a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="95000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:shade val="80000"/></a:schemeClr></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#,
        ln(6350),
        ln(12700),
        ln(19050)
    )
}

/// A level of a text style.
fn level(
    n: usize,
    mar_l: i64,
    indent: i64,
    size: u32,
    before: u32,
    bullet: bool,
    font: &str,
) -> String {
    let bu = if bullet {
        r#"<a:buFont typeface="Arial" panose="020B0604020202020204" pitchFamily="34" charset="0"/><a:buChar char="&#8226;"/>"#
    } else {
        "<a:buNone/>"
    };
    format!(
        r#"<a:lvl{n}pPr marL="{mar_l}" indent="{indent}" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPts val="{before}"/></a:spcBef>{bu}<a:defRPr sz="{size}" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+{font}-lt"/><a:ea typeface="+{font}-ea"/><a:cs typeface="+{font}-cs"/></a:defRPr></a:lvl{n}pPr>"#
    )
}

fn xfrm(x: i64, y: i64, w: i64, h: i64) -> String {
    format!(r#"<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>"#)
}

/// A placeholder: `ph` is the `p:ph` attributes, `pos` its place (none to
/// inherit), `body` the bodyPr and lstStyle, `text` its paragraphs.
fn placeholder(
    id: u32,
    name: &str,
    ph: &str,
    pos: Option<(i64, i64, i64, i64)>,
    body: &str,
    text: &str,
) -> String {
    let sp_pr = match pos {
        Some((x, y, w, h)) => format!(
            r#"<p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr>"#,
            xfrm(x, y, w, h)
        ),
        None => "<p:spPr/>".into(),
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr>{sp_pr}<p:txBody>{body}{text}</p:txBody></p:sp>"#
    )
}

const EMPTY_P: &str = r#"<a:p><a:endParaRPr lang="en-US"/></a:p>"#;
const SLIDE_NUMBER: &str = r#"<a:p><a:fld id="{3F6A1E2C-7B4D-4E8A-9C1F-2D5B6A7C8E90}" type="slidenum"><a:rPr lang="en-US"/><a:t>&#8249;#&#8250;</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p>"#;

fn sp_tree(shapes: &str) -> String {
    format!(
        r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree>"#
    )
}

/// Date, footer and slide number as a layout lists them, from `id` on.
fn footers(id: u32) -> String {
    [
        placeholder(
            id,
            "Date Placeholder",
            r#"type="dt" sz="half" idx="10""#,
            None,
            "<a:bodyPr/><a:lstStyle/>",
            EMPTY_P,
        ),
        placeholder(
            id + 1,
            "Footer Placeholder",
            r#"type="ftr" sz="quarter" idx="11""#,
            None,
            "<a:bodyPr/><a:lstStyle/>",
            EMPTY_P,
        ),
        placeholder(
            id + 2,
            "Slide Number Placeholder",
            r#"type="sldNum" sz="quarter" idx="12""#,
            None,
            "<a:bodyPr/><a:lstStyle/>",
            SLIDE_NUMBER,
        ),
    ]
    .concat()
}

fn master() -> String {
    let small = |algn: &str| {
        format!(
            r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0" anchor="ctr"/><a:lstStyle><a:lvl1pPr algn="{algn}"><a:defRPr sz="1200"><a:solidFill><a:schemeClr val="tx1"><a:tint val="75000"/></a:schemeClr></a:solidFill></a:defRPr></a:lvl1pPr></a:lstStyle>"#
        )
    };
    let shapes = [
        placeholder(2, "Title Placeholder 1", r#"type="title""#, Some((838_200, 365_125, 10_515_600, 1_325_563)), r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0" anchor="ctr"><a:normAutofit/></a:bodyPr><a:lstStyle/>"#, r#"<a:p><a:r><a:rPr lang="en-US"/><a:t>Click to edit Master title style</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#),
        placeholder(3, "Text Placeholder 2", r#"type="body" idx="1""#, Some((838_200, 1_825_625, 10_515_600, 4_351_338)), r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"><a:normAutofit/></a:bodyPr><a:lstStyle/>"#, r#"<a:p><a:pPr lvl="0"/><a:r><a:rPr lang="en-US"/><a:t>Click to edit Master text styles</a:t></a:r></a:p><a:p><a:pPr lvl="1"/><a:r><a:rPr lang="en-US"/><a:t>Second level</a:t></a:r></a:p><a:p><a:pPr lvl="2"/><a:r><a:rPr lang="en-US"/><a:t>Third level</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#),
        placeholder(4, "Date Placeholder 3", r#"type="dt" sz="half" idx="2""#, Some((838_200, 6_356_350, 2_743_200, 365_125)), &small("l"), EMPTY_P),
        placeholder(5, "Footer Placeholder 4", r#"type="ftr" sz="quarter" idx="3""#, Some((4_038_600, 6_356_350, 4_114_800, 365_125)), &small("ctr"), EMPTY_P),
        placeholder(6, "Slide Number Placeholder 5", r#"type="sldNum" sz="quarter" idx="4""#, Some((8_610_600, 6_356_350, 2_743_200, 365_125)), &small("r"), SLIDE_NUMBER),
    ]
    .concat();
    let mut title = String::from("<p:titleStyle>");
    title.push_str(&level(1, 0, 0, 4400, 0, false, "mj"));
    title.push_str("</p:titleStyle>");
    let mut body = String::from("<p:bodyStyle>");
    let sizes = [2800, 2400, 2000, 1800, 1800, 1800, 1800, 1800, 1800];
    for (i, size) in sizes.iter().enumerate() {
        let mar = 228_600 + 457_200 * i as i64;
        body.push_str(&level(
            i + 1,
            mar,
            -228_600,
            *size,
            if i == 0 { 1000 } else { 500 },
            true,
            "mn",
        ));
    }
    body.push_str("</p:bodyStyle>");
    let mut other = String::from(r#"<p:otherStyle><a:defPPr><a:defRPr lang="en-US"/></a:defPPr>"#);
    for i in 0..9 {
        other.push_str(&level(i + 1, 457_200 * i as i64, 0, 1800, 0, false, "mn"));
    }
    other.push_str("</p:otherStyle>");
    let layout_ids: String = (1..=6)
        .map(|i| {
            format!(
                r#"<p:sldLayoutId id="{}" r:id="rId{i}"/>"#,
                2_147_483_648u64 + i
            )
        })
        .collect();
    format!(
        r#"{DECL}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg>{}</p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst>{layout_ids}</p:sldLayoutIdLst><p:txStyles>{title}{body}{other}</p:txStyles></p:sldMaster>"#,
        sp_tree(&shapes)
    )
}

const CENTERED_BIG: &str = r#"<a:bodyPr anchor="b"/><a:lstStyle><a:lvl1pPr algn="ctr"><a:defRPr sz="6000"/></a:lvl1pPr></a:lstStyle>"#;
const PLAIN: &str = "<a:bodyPr/><a:lstStyle/>";

fn layout(kind: &str, name: &str, shapes: &str) -> String {
    format!(
        r#"{DECL}<p:sldLayout {NS} type="{kind}" preserve="1"><p:cSld name="{name}">{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#,
        sp_tree(shapes)
    )
}

fn layouts() -> Vec<(&'static str, String)> {
    let title = |id: u32| placeholder(id, "Title", r#"type="title""#, None, PLAIN, EMPTY_P);
    let body_style = r#"<a:bodyPr><a:normAutofit/></a:bodyPr><a:lstStyle><a:lvl1pPr marL="0" indent="0" algn="ctr"><a:buNone/><a:defRPr sz="2400"/></a:lvl1pPr></a:lstStyle>"#;
    let section_body = r#"<a:bodyPr/><a:lstStyle><a:lvl1pPr marL="0" indent="0"><a:buNone/><a:defRPr sz="2400"><a:solidFill><a:schemeClr val="tx1"><a:tint val="75000"/></a:schemeClr></a:solidFill></a:defRPr></a:lvl1pPr></a:lstStyle>"#;
    vec![
        (
            "Title Slide",
            layout(
                "title",
                "Title Slide",
                &[
                    placeholder(2, "Title 1", r#"type="ctrTitle""#, Some((1_524_000, 1_122_363, 9_144_000, 2_387_600)), CENTERED_BIG, EMPTY_P),
                    placeholder(3, "Subtitle 2", r#"type="subTitle" idx="1""#, Some((1_524_000, 3_602_038, 9_144_000, 1_655_762)), body_style, EMPTY_P),
                    footers(4),
                ]
                .concat(),
            ),
        ),
        (
            "Title and Content",
            layout(
                "obj",
                "Title and Content",
                &[title(2), placeholder(3, "Content Placeholder 2", r#"idx="1""#, None, PLAIN, EMPTY_P), footers(4)].concat(),
            ),
        ),
        (
            "Section Header",
            layout(
                "secHead",
                "Section Header",
                &[
                    placeholder(2, "Title 1", r#"type="title""#, Some((831_850, 1_709_738, 10_515_600, 2_852_737)), r#"<a:bodyPr anchor="b"/><a:lstStyle><a:lvl1pPr><a:defRPr sz="6000"/></a:lvl1pPr></a:lstStyle>"#, EMPTY_P),
                    placeholder(3, "Text Placeholder 2", r#"type="body" idx="1""#, Some((831_850, 4_589_463, 10_515_600, 1_500_187)), section_body, EMPTY_P),
                    footers(4),
                ]
                .concat(),
            ),
        ),
        (
            "Two Content",
            layout(
                "twoObj",
                "Two Content",
                &[
                    title(2),
                    placeholder(3, "Content Placeholder 2", r#"sz="half" idx="1""#, Some((838_200, 1_825_625, 5_181_600, 4_351_338)), PLAIN, EMPTY_P),
                    placeholder(4, "Content Placeholder 3", r#"sz="half" idx="2""#, Some((6_172_200, 1_825_625, 5_181_600, 4_351_338)), PLAIN, EMPTY_P),
                    footers(5),
                ]
                .concat(),
            ),
        ),
        ("Title Only", layout("titleOnly", "Title Only", &[title(2), footers(3)].concat())),
        ("Blank", layout("blank", "Blank", &footers(2))),
    ]
}

fn rel(id: &str, kind: &str, target: &str) -> Relationship {
    Relationship {
        id: id.into(),
        rel_type: format!("{REL_BASE}{kind}"),
        target: target.into(),
        external: false,
    }
}

/// The package of a new presentation, without slides.
fn package() -> Result<Package, Error> {
    let mut p = Package::new();
    let pml = format!("{CT}presentationml.");
    p.set_part(
        "/ppt/presentation.xml",
        &format!("{pml}presentation.main+xml"),
        format!(
            r#"{DECL}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldSz cx="{W}" cy="{H}"/><p:notesSz cx="{H}" cy="{}"/><p:defaultTextStyle><a:defPPr><a:defRPr lang="en-US"/></a:defPPr>{}</p:defaultTextStyle></p:presentation>"#,
            9_144_000,
            (0..9)
                .map(|i| level(i + 1, 457_200 * i as i64, 0, 1800, 0, false, "mn"))
                .collect::<String>()
        ),
    )?;
    p.set_part("/ppt/theme/theme1.xml", &format!("{CT}theme+xml"), theme())?;
    p.set_part(
        "/ppt/slideMasters/slideMaster1.xml",
        &format!("{pml}slideMaster+xml"),
        master(),
    )?;
    for (i, (_, xml)) in layouts().into_iter().enumerate() {
        let name = format!("/ppt/slideLayouts/slideLayout{}.xml", i + 1);
        p.set_part(&name, &format!("{pml}slideLayout+xml"), xml)?;
        p.add_relationship(
            Some(&name),
            rel("rId1", "slideMaster", "../slideMasters/slideMaster1.xml"),
        )?;
        p.add_relationship(
            Some("/ppt/slideMasters/slideMaster1.xml"),
            rel(
                &format!("rId{}", i + 1),
                "slideLayout",
                &format!("../slideLayouts/slideLayout{}.xml", i + 1),
            ),
        )?;
    }
    p.add_relationship(
        Some("/ppt/slideMasters/slideMaster1.xml"),
        rel("rId7", "theme", "../theme/theme1.xml"),
    )?;
    p.set_part(
        "/ppt/presProps.xml",
        &format!("{pml}presProps+xml"),
        format!(r#"{DECL}<p:presentationPr {NS}/>"#),
    )?;
    p.set_part(
        "/ppt/viewProps.xml",
        &format!("{pml}viewProps+xml"),
        format!(r#"{DECL}<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz="15620"/><p:restoredTop sz="94660"/></p:normalViewPr><p:gridSpacing cx="76200" cy="76200"/></p:viewPr>"#),
    )?;
    p.set_part(
        "/ppt/tableStyles.xml",
        &format!("{CT}presentationml.tableStyles+xml"),
        format!(r#"{DECL}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>"#),
    )?;
    let pres = Some("/ppt/presentation.xml");
    p.add_relationship(
        pres,
        rel("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
    )?;
    p.add_relationship(pres, rel("rId2", "theme", "theme/theme1.xml"))?;
    p.add_relationship(pres, rel("rId3", "presProps", "presProps.xml"))?;
    p.add_relationship(pres, rel("rId4", "viewProps", "viewProps.xml"))?;
    p.add_relationship(pres, rel("rId5", "tableStyles", "tableStyles.xml"))?;
    p.set_part(
        "/docProps/core.xml",
        "application/vnd.openxmlformats-package.core-properties+xml",
        format!(r#"{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"/>"#),
    )?;
    p.set_part(
        "/docProps/app.xml",
        &format!("{CT}extended-properties+xml"),
        format!(r#"{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Nexis</Application><PresentationFormat>Widescreen</PresentationFormat></Properties>"#),
    )?;
    p.add_relationship(None, rel("rId1", "officeDocument", "ppt/presentation.xml"))?;
    p.add_relationship(
        None,
        Relationship {
            id: "rId2".into(),
            rel_type: "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties".into(),
            target: "docProps/core.xml".into(),
            external: false,
        },
    )?;
    p.add_relationship(None, rel("rId3", "extended-properties", "docProps/app.xml"))?;
    Ok(p)
}

impl PptxFile {
    /// A file with a master and layouts but no slides, for a presentation
    /// made from nothing.
    pub fn new() -> Result<PptxFile, Error> {
        let (_, file) = read::read_package(package()?, "/ppt/presentation.xml".into())?;
        Ok(file)
    }
}

/// A new 16:9 presentation with one empty title slide, and the file to
/// save it into.
pub fn blank() -> Result<(Presentation, PptxFile), Error> {
    let (mut pres, file) = read::read_package(package()?, "/ppt/presentation.xml".into())?;
    let title = *pres
        .layouts
        .iter()
        .find(|(_, l)| l.kind.as_deref() == Some("title"))
        .ok_or(Error::Missing("title layout"))?
        .0;
    let op = pres
        .add_slide(title, 0)
        .map_err(|e| Error::Model(e.to_string()))?;
    pres.apply(&op).map_err(|e| Error::Model(e.to_string()))?;
    Ok((pres, file))
}

/// Writes a presentation made from nothing.
pub fn save_new(pres: &Presentation) -> Result<Vec<u8>, Error> {
    PptxFile::new()?.save(pres)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_presentation_names_the_font_for_nepali() {
        let (pres, _) = blank().unwrap();
        let file = save_new(&pres).unwrap();
        let pres = crate::open(&file).unwrap().0;
        let theme = &pres.masters.values().next().unwrap().theme;
        assert_eq!(theme.minor.cs, "Nirmala UI");
        assert_eq!(theme.major.cs, "Nirmala UI");
    }
}
