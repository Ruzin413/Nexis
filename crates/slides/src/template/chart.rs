//! A chart as the markup of its part, and the workbook behind its numbers.

use super::colors::{Spec, c};
use super::draw::{Fill, Line, escape, line_xml};

const NS: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
const NOTHING: &str = r#"<c:dLbls><c:showLegendKey val="0"/><c:showVal val="0"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls>"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Column,
    Stacked,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        match name {
            "bar" => Kind::Bar,
            "colstack" | "stacked" => Kind::Stacked,
            "line" => Kind::Line,
            "area" => Kind::Area,
            "pie" => Kind::Pie,
            "doughnut" | "donut" | "ring" => Kind::Doughnut,
            _ => Kind::Column,
        }
    }

    pub fn is_round(self) -> bool {
        matches!(self, Kind::Pie | Kind::Doughnut)
    }
}

pub(super) struct Plan {
    pub kind: Kind,
    pub names: Vec<String>,
    /// As many numbers as there are names.
    pub series: Vec<(String, Vec<f64>)>,
    pub colors: Vec<Spec>,
    /// Points.
    pub size: f64,
    /// "t", "r" or "b".
    pub legend: Option<&'static str>,
    pub labels: bool,
    pub format: String,
    /// The numbers at the side, with lines across.
    pub axis: bool,
    /// Every bar of the only series has a color of its own.
    pub many: bool,
    /// Letters on slices and stacked bars, for each of `colors`.
    pub inks: Vec<Spec>,
}

/// The parts of a chart in a file.
#[derive(Clone, Debug)]
pub(super) struct ChartData {
    pub xml: String,
    pub book: Vec<u8>,
}

impl Plan {
    /// What a screen reader says.
    pub fn about(&self) -> String {
        let series: Vec<&str> = self.series.iter().map(|s| s.0.as_str()).collect();
        format!("Chart: {} by {}", series.join(", "), self.names.join(", "))
    }

    pub fn data(&self) -> ChartData {
        ChartData {
            xml: self.xml(),
            book: self.workbook(),
        }
    }

    fn words(&self, color: Spec, bold: bool) -> String {
        format!(
            r#"<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="{}" b="{}">{}</a:defRPr></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr>"#,
            (self.size * 100.0).round(),
            u8::from(bold),
            Fill::One(color).xml()
        )
    }

    fn color(&self, i: usize) -> Spec {
        let given = self.colors.get(i % self.colors.len().max(1));
        given.copied().unwrap_or(c("accent1"))
    }

    fn ink(&self, i: usize) -> Spec {
        let given = self.inks.get(i % self.inks.len().max(1));
        given.copied().unwrap_or(c("back"))
    }

    /// Of the series `i`.
    fn labels(&self, i: usize) -> String {
        if !self.labels {
            return NOTHING.into();
        }
        let (place, inside) = match self.kind {
            Kind::Column | Kind::Bar => ("outEnd", false),
            Kind::Line => ("t", false),
            Kind::Stacked => ("ctr", true),
            Kind::Pie => ("inEnd", true),
            Kind::Doughnut | Kind::Area => ("", self.kind == Kind::Doughnut),
        };
        let place = match place {
            "" => String::new(),
            p => format!(r#"<c:dLblPos val="{p}"/>"#),
        };
        let percent = self.kind.is_round();
        let format = if percent { "0%" } else { self.format.as_str() };
        let one = |ink: Spec| {
            format!(
                r#"<c:numFmt formatCode="{}" sourceLinked="0"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>{}{place}<c:showLegendKey val="0"/><c:showVal val="{}"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="{}"/><c:showBubbleSize val="0"/>"#,
                escape(format),
                self.words(ink, true),
                u8::from(!percent),
                u8::from(percent)
            )
        };
        // Every slice has a color of its own.
        let slices = if percent { self.names.len() } else { 0 };
        let each: String = (0..slices)
            .map(|k| format!(r#"<c:dLbl><c:idx val="{k}"/>{}</c:dLbl>"#, one(self.ink(k))))
            .collect();
        let ink = if inside { self.ink(i) } else { c("text") };
        format!("<c:dLbls>{each}{}</c:dLbls>", one(ink))
    }

    fn series(&self, i: usize) -> String {
        let (name, values) = &self.series[i];
        let n = self.names.len();
        let col = char::from(b'B' + i as u8);
        let color = self.color(i);
        let mut out = format!(
            r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>"#,
            escape(name)
        );
        let round = self.kind.is_round();
        let edge = line_xml(round.then(|| Line::new(c("back"), 2.0)));
        let paint = |color: Spec| format!("<c:spPr>{}{edge}</c:spPr>", Fill::One(color).xml());
        match self.kind {
            Kind::Line => {
                out += &format!(
                    r#"<c:spPr>{}</c:spPr><c:marker><c:symbol val="circle"/><c:size val="8"/><c:spPr>{}{}</c:spPr></c:marker>"#,
                    line_xml(Some(Line::new(color, 3.5))),
                    Fill::One(c("back")).xml(),
                    line_xml(Some(Line::new(color, 2.5)))
                );
            }
            Kind::Pie | Kind::Doughnut => {}
            Kind::Area => out += &paint(color),
            _ => {
                out += &paint(color);
                out += r#"<c:invertIfNegative val="0"/>"#;
            }
        }
        if round || self.many && !matches!(self.kind, Kind::Line | Kind::Area) {
            let extra = if round {
                ""
            } else {
                r#"<c:invertIfNegative val="0"/>"#
            };
            for k in 0..n {
                out += &format!(
                    r#"<c:dPt><c:idx val="{k}"/>{extra}<c:bubble3D val="0"/>{}</c:dPt>"#,
                    paint(self.color(k))
                );
            }
        }
        if self.labels {
            out += &self.labels(i);
        }
        let point = |(k, v): (usize, String)| format!(r#"<c:pt idx="{k}"><c:v>{v}</c:v></c:pt>"#);
        let names: String = self
            .names
            .iter()
            .map(|v| escape(v))
            .enumerate()
            .map(point)
            .collect();
        let numbers: String = values
            .iter()
            .map(f64::to_string)
            .enumerate()
            .map(point)
            .collect();
        let end = n + 1;
        out += &format!(
            r#"<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${end}</c:f><c:strCache><c:ptCount val="{n}"/>{names}</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${end}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{n}"/>{numbers}</c:numCache></c:numRef></c:val>"#
        );
        if self.kind == Kind::Line {
            out += r#"<c:smooth val="0"/>"#;
        }
        out + "</c:ser>"
    }

    fn axes(&self) -> String {
        let flat = self.kind == Kind::Bar;
        let (order, names_at, numbers_at) = match flat {
            true => ("maxMin", "l", "t"),
            false => ("minMax", "b", "l"),
        };
        let rule = match self.axis {
            true => format!(
                "<c:majorGridlines><c:spPr>{}</c:spPr></c:majorGridlines>",
                line_xml(Some(Line::new(c("text@18"), 1.0)))
            ),
            false => String::new(),
        };
        let negative = self.series.iter().flat_map(|s| &s.1).any(|v| *v < 0.0);
        let least = if negative { "" } else { r#"<c:min val="0"/>"# };
        let words = self.words(c("text"), false);
        let between = if self.kind == Kind::Area {
            "midCat"
        } else {
            "between"
        };
        format!(
            r#"<c:catAx><c:axId val="111111111"/><c:scaling><c:orientation val="{order}"/></c:scaling><c:delete val="0"/><c:axPos val="{names_at}"/><c:numFmt formatCode="General" sourceLinked="0"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="low"/><c:spPr>{}</c:spPr>{words}<c:crossAx val="222222222"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx><c:valAx><c:axId val="222222222"/><c:scaling><c:orientation val="minMax"/>{least}</c:scaling><c:delete val="{}"/><c:axPos val="{numbers_at}"/>{rule}<c:numFmt formatCode="{}" sourceLinked="0"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:spPr><a:ln><a:noFill/></a:ln></c:spPr>{words}<c:crossAx val="111111111"/><c:crosses val="autoZero"/><c:crossBetween val="{between}"/></c:valAx>"#,
            line_xml(Some(Line::new(c("text@50"), 1.0))),
            u8::from(!self.axis),
            escape(&self.format),
        )
    }

    fn xml(&self) -> String {
        let series: String = (0..self.series.len()).map(|i| self.series(i)).collect();
        let ids = r#"<c:axId val="111111111"/><c:axId val="222222222"/>"#;
        let bars = |way: &str, grouping: &str, lap: i32| {
            format!(
                r#"<c:barChart><c:barDir val="{way}"/><c:grouping val="{grouping}"/><c:varyColors val="0"/>{series}{NOTHING}<c:gapWidth val="60"/><c:overlap val="{lap}"/>{ids}</c:barChart>"#
            )
        };
        let plot = match self.kind {
            Kind::Column => bars("col", "clustered", -10),
            Kind::Bar => bars("bar", "clustered", -10),
            Kind::Stacked => bars("col", "stacked", 100),
            Kind::Line => format!(
                r#"<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>{series}{NOTHING}<c:marker val="1"/>{ids}</c:lineChart>"#
            ),
            Kind::Area => format!(
                r#"<c:areaChart><c:grouping val="standard"/><c:varyColors val="0"/>{series}{NOTHING}{ids}</c:areaChart>"#
            ),
            Kind::Pie => format!(
                r#"<c:pieChart><c:varyColors val="1"/>{series}{NOTHING}<c:firstSliceAng val="0"/></c:pieChart>"#
            ),
            Kind::Doughnut => format!(
                r#"<c:doughnutChart><c:varyColors val="1"/>{series}{NOTHING}<c:firstSliceAng val="0"/><c:holeSize val="62"/></c:doughnutChart>"#
            ),
        };
        let axes = match self.kind.is_round() {
            true => String::new(),
            false => self.axes(),
        };
        let legend = self.legend.map_or(String::new(), |at| {
            let words = self.words(c("text"), false);
            format!(r#"<c:legend><c:legendPos val="{at}"/><c:overlay val="0"/>{words}</c:legend>"#)
        });
        format!(
            r#"{DECL}<c:chartSpace {NS}><c:date1904 val="0"/><c:roundedCorners val="0"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>{plot}{axes}<c:spPr><a:noFill/></c:spPr></c:plotArea>{legend}<c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr><c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#
        )
    }

    /// The smallest workbook Excel opens.
    fn workbook(&self) -> Vec<u8> {
        let text = |at: String, v: &str| {
            let v = escape(v);
            format!(r#"<c r="{at}" t="inlineStr"><is><t>{v}</t></is></c>"#)
        };
        let col = |i: usize| char::from(b'B' + i as u8);
        let heads = self.series.iter().enumerate();
        let heads: String = heads
            .map(|(i, s)| text(format!("{}1", col(i)), &s.0))
            .collect();
        let mut rows = format!(r#"<row r="1">{heads}</row>"#);
        for (k, name) in self.names.iter().enumerate() {
            let r = k + 2;
            let mut cells = text(format!("A{r}"), name);
            for (i, s) in self.series.iter().enumerate() {
                if let Some(v) = s.1.get(k) {
                    cells += &format!(r#"<c r="{}{r}"><v>{v}</v></c>"#, col(i));
                }
            }
            rows += &format!(r#"<row r="{r}">{cells}</row>"#);
        }
        const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
        let mut p = super::package::Parts::default();
        p.link(
            None,
            "rId1",
            &format!("{REL}/officeDocument"),
            "xl/workbook.xml",
        );
        p.part(
            "/xl/workbook.xml",
            &format!("{CT}.sheet.main+xml"),
            format!(
                r#"{DECL}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        );
        p.link(
            Some("/xl/workbook.xml"),
            "rId1",
            &format!("{REL}/worksheet"),
            "worksheets/sheet1.xml",
        );
        p.part(
            "/xl/worksheets/sheet1.xml",
            &format!("{CT}.worksheet+xml"),
            format!(r#"{DECL}<worksheet xmlns="{MAIN}"><sheetData>{rows}</sheetData></worksheet>"#),
        );
        // Names and types are ours, so this cannot fail; a chart without
        // its workbook still shows.
        p.save().unwrap_or_default()
    }
}
