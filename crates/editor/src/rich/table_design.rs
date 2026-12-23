//! The looks a table can be given, with Word's own names and colours, so
//! that Word knows them again.

use std::sync::Arc;

use ed_model::doc::{
    CharFormat, Color, Doc, LineSpacing, ParaFormat, Style, StyleKind, Theme, ThemeColor,
};
use ed_model::doc_ops::DocOp;

use super::markup;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableDesign {
    /// Black lines round every cell.
    Grid,
    /// Light grey lines, the first row bold.
    Light,
    /// Only thin lines between the rows, the first row bold.
    Plain,
    /// A coloured first row over shaded bands.
    Gray,
    Blue,
    Orange,
    Green,
}

/// Parts of a table its design can treat in their own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TablePart {
    HeaderRow,
    TotalRow,
    Bands,
    FirstColumn,
    LastColumn,
}

impl TablePart {
    pub const ALL: [TablePart; 5] = [
        TablePart::HeaderRow,
        TablePart::TotalRow,
        TablePart::Bands,
        TablePart::FirstColumn,
        TablePart::LastColumn,
    ];

    /// The bit and the attribute of `w:tblLook`; for bands they mean the
    /// opposite.
    pub(crate) fn code(self) -> (u32, &'static str) {
        match self {
            TablePart::HeaderRow => (0x20, "firstRow"),
            TablePart::TotalRow => (0x40, "lastRow"),
            TablePart::Bands => (0x200, "noHBand"),
            TablePart::FirstColumn => (0x80, "firstColumn"),
            TablePart::LastColumn => (0x100, "lastColumn"),
        }
    }
}

impl TableDesign {
    pub const ALL: [TableDesign; 7] = [
        TableDesign::Grid,
        TableDesign::Light,
        TableDesign::Plain,
        TableDesign::Gray,
        TableDesign::Blue,
        TableDesign::Orange,
        TableDesign::Green,
    ];

    pub fn id(self) -> &'static str {
        match self {
            TableDesign::Grid => "TableGrid",
            TableDesign::Light => "GridTable1Light",
            TableDesign::Plain => "PlainTable2",
            TableDesign::Gray => "GridTable4",
            TableDesign::Blue => "GridTable4-Accent1",
            TableDesign::Orange => "GridTable4-Accent2",
            TableDesign::Green => "GridTable4-Accent6",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TableDesign::Grid => "Table Grid",
            TableDesign::Light => "Grid Table 1 Light",
            TableDesign::Plain => "Plain Table 2",
            TableDesign::Gray => "Grid Table 4",
            TableDesign::Blue => "Grid Table 4 Accent 1",
            TableDesign::Orange => "Grid Table 4 Accent 2",
            TableDesign::Green => "Grid Table 4 Accent 6",
        }
    }

    /// Colours of the first row, the lines and the bands.
    pub fn colors(self) -> Option<[u32; 3]> {
        match self {
            TableDesign::Gray => Some([0x000000, 0x666666, 0xCCCCCC]),
            TableDesign::Blue => Some([0x4472C4, 0x8EAADB, 0xD9E2F3]),
            TableDesign::Orange => Some([0xED7D31, 0xF4B083, 0xFBE4D5]),
            TableDesign::Green => Some([0x70AD47, 0xA8D08D, 0xE2EFD9]),
            _ => None,
        }
    }

    /// The accent of the theme its colours come from, as in Word.
    fn accent(self) -> Option<(ThemeColor, &'static str)> {
        match self {
            TableDesign::Blue => Some((ThemeColor::Accent1, "accent1")),
            TableDesign::Orange => Some((ThemeColor::Accent2, "accent2")),
            TableDesign::Green => Some((ThemeColor::Accent6, "accent6")),
            _ => None,
        }
    }

    /// The style, its elements named with prefix `p`.
    fn style(self, p: &str, based_on: Option<&str>, theme: &Theme) -> Style {
        let line = |side: &str, size: u32, color: &str| {
            format!(
                "<{p}{side} {p}val=\"single\" {p}sz=\"{size}\" {p}space=\"0\" {p}color=\"{color}\"/>"
            )
        };
        let lines = |sides: &[&str], size: u32, color: &str| -> String {
            sides.iter().map(|s| line(s, size, color)).collect()
        };
        let all = ["top", "left", "bottom", "right", "insideH", "insideV"];
        let part = |kind: &str, bold: bool, color: Option<&str>, cell: String| {
            let mut run = String::new();
            if bold {
                run = format!("<{p}b/><{p}bCs/>");
            }
            if let Some(c) = color {
                run.push_str(&format!("<{p}color {p}val=\"{c}\"/>"));
            }
            format!(
                "<{p}tblStylePr {p}type=\"{kind}\"><{p}rPr>{run}</{p}rPr>\
                 <{p}tcPr>{cell}</{p}tcPr></{p}tblStylePr>"
            )
        };
        let borders = |inner: String| format!("<{p}tcBorders>{inner}</{p}tcBorders>");
        let fill = |c: u32, of: &str| {
            format!("<{p}shd {p}val=\"clear\" {p}color=\"auto\" {p}fill=\"{c:06X}{of}\"/>")
        };
        let (table, parts) = match self {
            TableDesign::Grid => (lines(&all, 4, "auto"), String::new()),
            TableDesign::Light => (
                lines(&all, 4, "999999"),
                part(
                    "firstRow",
                    true,
                    None,
                    borders(line("bottom", 12, "666666")),
                ) + &part("lastRow", true, None, borders(line("top", 4, "666666")))
                    + &part("firstCol", true, None, String::new())
                    + &part("lastCol", true, None, String::new()),
            ),
            TableDesign::Plain => (
                lines(&["top", "bottom"], 4, "7F7F7F"),
                part("firstRow", true, None, borders(line("bottom", 4, "7F7F7F")))
                    + &part("lastRow", true, None, borders(line("top", 4, "7F7F7F")))
                    + &part("firstCol", true, None, String::new())
                    + &part("lastCol", true, None, String::new())
                    + &part(
                        "band1Horz",
                        false,
                        None,
                        borders(lines(&["top", "bottom"], 4, "7F7F7F")),
                    ),
            ),
            _ => {
                let [mut head, mut edge, mut band] = self.colors().unwrap_or_default();
                // Words after a colour that name the theme's, and how much
                // white goes into it.
                let mut of_head = String::new();
                let (mut of_edge, mut of_band) = (String::new(), String::new());
                if let Some((color, name)) = self.accent() {
                    let of = |tint: Option<u8>| {
                        theme.color_rgb(&Color::Theme {
                            color,
                            tint,
                            shade: None,
                        })
                    };
                    (head, edge, band) = (of(None), of(Some(0x99)), of(Some(0x33)));
                    of_head = format!("\" {p}themeColor=\"{name}");
                    of_edge = format!("{of_head}\" {p}themeTint=\"99");
                    of_band = format!("\" {p}themeFill=\"{name}\" {p}themeFillTint=\"33");
                }
                let head_color = format!("{head:06X}{of_head}");
                let head_fill = of_head.replace("themeColor", "themeFill");
                let sides = ["top", "left", "bottom", "right"];
                (
                    lines(&all, 4, &format!("{edge:06X}{of_edge}")),
                    part(
                        "firstRow",
                        true,
                        Some("FFFFFF"),
                        borders(lines(&sides, 4, &head_color)) + &fill(head, &head_fill),
                    ) + &part("lastRow", true, None, borders(line("top", 12, &head_color)))
                        + &part("firstCol", true, None, String::new())
                        + &part("lastCol", true, None, String::new())
                        + &part("band1Horz", false, None, fill(band, &of_band)),
                )
            }
        };
        let mut s = Style::new(self.id(), self.name(), StyleKind::Table);
        s.based_on = based_on.map(str::to_string);
        s.para = ParaFormat {
            space_after: Some(0),
            line_spacing: Some(LineSpacing::Auto(240)),
            ..Default::default()
        };
        s.chars = CharFormat::default();
        let based = based_on.map_or(String::new(), |b| format!("<{p}basedOn {p}val=\"{b}\"/>"));
        let bands = if self.colors().is_some() || self == TableDesign::Plain {
            format!("<{p}tblStyleRowBandSize {p}val=\"1\"/>")
        } else {
            String::new()
        };
        s.origin = Some(Arc::from(format!(
            "<{p}style {p}type=\"table\" {p}styleId=\"{}\"><{p}name {p}val=\"{}\"/>{based}\
             <{p}pPr><{p}spacing {p}after=\"0\" {p}line=\"240\" {p}lineRule=\"auto\"/></{p}pPr>\
             <{p}tblPr>{bands}<{p}tblBorders>{table}</{p}tblBorders></{p}tblPr>{parts}</{p}style>",
            self.id(),
            self.name(),
        )));
        s
    }

    /// The operation that gives `doc` this design's style, if it lacks it.
    pub(crate) fn define(self, doc: &Doc) -> Option<DocOp> {
        if doc.styles.contains_key(self.id()) {
            return None;
        }
        let normal = doc.default_style(StyleKind::Table).map(|s| s.id.as_str());
        Some(DocOp::SetStyle {
            id: self.id().into(),
            style: Some(self.style(&prefix(doc), normal, &doc.theme)),
        })
    }
}

/// The prefix the document's markup has for Word's elements, with its colon.
pub(crate) fn prefix(doc: &Doc) -> String {
    doc.page_origin
        .as_deref()
        .or_else(|| doc.styles.values().find_map(|s| s.origin.as_deref()))
        .map_or("w:", markup::prefix)
        .to_string()
}
