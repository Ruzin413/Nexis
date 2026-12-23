//! The two parts Excel wants beside every chart of the later types: how its
//! elements look and its colors. Without them it refuses the whole file. Ours
//! say nothing special, for the chart itself has all of it.

use std::fmt::Write;

use ed_opc::Package;

use crate::Error;
use crate::links;

const STYLE_CT: &str = "application/vnd.ms-office.chartstyle+xml";
const COLORS_CT: &str = "application/vnd.ms-office.chartcolorstyle+xml";
const RELS: &str = "http://schemas.microsoft.com/office/2011/relationships/";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";
const NAMESPACES: &str = "xmlns:cs=\"http://schemas.microsoft.com/office/drawing/2012/chartStyle\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";

/// In the order of the schema, which wants all of them.
const ELEMENTS: [&str; 30] = [
    "axisTitle",
    "categoryAxis",
    "chartArea",
    "dataLabel",
    "dataLabelCallout",
    "dataPoint",
    "dataPoint3D",
    "dataPointLine",
    "dataPointMarker",
    "dataPointWireframe",
    "dataTable",
    "downBar",
    "dropLine",
    "errorBar",
    "floor",
    "gridlineMajor",
    "gridlineMinor",
    "hiLoLine",
    "leaderLine",
    "legend",
    "plotArea",
    "plotArea3D",
    "seriesAxis",
    "seriesLine",
    "title",
    "trendline",
    "trendlineLabel",
    "upBar",
    "valueAxis",
    "wall",
];

fn style() -> String {
    let mut out = format!("<cs:chartStyle {NAMESPACES} id=\"410\">");
    for name in ELEMENTS {
        let _ = write!(
            out,
            "<cs:{name}><cs:lnRef idx=\"0\"/><cs:fillRef idx=\"0\"/><cs:effectRef idx=\"0\"/><cs:fontRef idx=\"minor\"><a:schemeClr val=\"tx1\"/></cs:fontRef></cs:{name}>"
        );
        if name == "dataPointMarker" {
            out += "<cs:dataPointMarkerLayout symbol=\"circle\" size=\"5\"/>";
        }
    }
    out + "</cs:chartStyle>"
}

fn colors() -> String {
    let mut out = format!("<cs:colorStyle {NAMESPACES} meth=\"cycle\" id=\"10\">");
    for i in 1..=6 {
        let _ = write!(out, "<a:schemeClr val=\"accent{i}\"/>");
    }
    out + "<cs:variation/></cs:colorStyle>"
}

/// Puts both beside the chart in the part `chart`.
pub(crate) fn add(package: &mut Package, chart: &str) -> Result<(), Error> {
    for (name, kind, content_type, xml) in [
        ("style", "chartStyle", STYLE_CT, style()),
        ("colors", "chartColorStyle", COLORS_CT, colors()),
    ] {
        let file = links::free_name(package, &format!("/xl/charts/{name}"), ".xml");
        package.set_part(&file, content_type, format!("{HEAD}{xml}"))?;
        links::link(package, chart, &file, &format!("{RELS}{kind}"))?;
    }
    Ok(())
}
