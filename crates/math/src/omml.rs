//! Equations as Office files hold them (`m:oMath`).

use std::fmt::Write;

use crate::Error;
use crate::letters::folded;
use crate::tree::*;
use crate::xml::{self, Node as Element};

/// The namespace of `m:` in what is written.
pub const NAMESPACE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// Equations in a paragraph of their own (`m:oMathPara`), one below the other.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Display {
    /// None for how the document has it, which is in the middle.
    pub align: Option<Align>,
    pub equations: Vec<Row>,
}

/// Reads one `m:oMath` element. Any prefix will do; those that it does not
/// declare are fine.
pub fn read(markup: &str) -> Result<Row, Error> {
    let root = xml::parse(markup)?;
    if root.name != "oMath" {
        return Err(Error::NotMath);
    }
    Ok(row(&root))
}

/// Reads one `m:oMathPara` element.
pub fn read_display(markup: &str) -> Result<Display, Error> {
    let root = xml::parse(markup)?;
    if root.name != "oMathPara" {
        return Err(Error::NotMath);
    }
    let align = root.child("oMathParaPr").and_then(|p| p.val("jc"));
    let equations = root.children.iter().filter(|c| c.name == "oMath");
    Ok(Display {
        align: align.and_then(|a| match a.as_str() {
            "left" => Some(Align::Left),
            "right" => Some(Align::Right),
            "center" => Some(Align::Center),
            _ => None,
        }),
        equations: equations.map(row).collect(),
    })
}

/// The element `m:oMath`. `format` is the markup of the look for the parts
/// that have none of their own; Word wants its font named there.
pub fn write(row: &Row, format: &str) -> String {
    let mut out = String::from("<m:oMath>");
    write_row(&mut out, row, format);
    out + "</m:oMath>"
}

/// The element `m:oMathPara`.
pub fn write_display(display: &Display, format: &str) -> String {
    let mut out = String::from("<m:oMathPara>");
    if let Some(align) = display.align {
        let name = match align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        };
        let _ = write!(
            out,
            r#"<m:oMathParaPr><m:jc m:val="{name}"/></m:oMathParaPr>"#
        );
    }
    for row in &display.equations {
        out += &write(row, format);
    }
    out + "</m:oMathPara>"
}

/// Signs that have their limits at the side unless a file says otherwise.
pub(crate) fn is_integral(c: char) -> bool {
    ('\u{222B}'..='\u{2233}').contains(&c) || ('\u{2A0B}'..='\u{2A1C}').contains(&c)
}

fn row(parent: &Element) -> Row {
    let mut out = Vec::new();
    for child in &parent.children {
        // Boxes only group; what is in them stands in the row.
        if child.name == "box" {
            out.extend(child.child("e").map(row).unwrap_or_default());
        } else if !child.name.ends_with("Pr") {
            out.push(node(child));
        }
    }
    tidy_row(&mut out);
    out
}

fn tidy_row(out: &mut Row) {
    out.retain(|n| n.as_text().is_none_or(|t| !t.text.is_empty()));
}

fn node(e: &Element) -> Node {
    if e.name == "r" {
        return run(e);
    }
    let properties = e.children.iter().find(|c| c.name.ends_with("Pr"));
    let part = |name: &str| e.child(name).map(row).unwrap_or_default();
    let flag = |name: &str| properties.and_then(|p| p.flag(name));
    let value = |name: &str| properties.and_then(|p| p.val(name));
    // Present without a value means that there is no sign.
    let sign = |name: &str, other: char| match properties.and_then(|p| p.child(name)) {
        Some(c) => c.attr("val").and_then(|v| v.chars().next()),
        None => Some(other),
    };
    let kind = match e.name {
        "f" => Kind::Fraction {
            line: match value("type").as_deref() {
                Some("noBar") => FractionLine::None,
                Some("skw") => FractionLine::Skewed,
                Some("lin") => FractionLine::Linear,
                _ => FractionLine::Bar,
            },
            num: part("num"),
            den: part("den"),
        },
        "sSub" | "sSup" | "sSubSup" => Kind::Script {
            base: part("e"),
            sub: (e.name != "sSup").then(|| part("sub")),
            sup: (e.name != "sSub").then(|| part("sup")),
        },
        "sPre" => Kind::Before {
            sub: part("sub"),
            sup: part("sup"),
            base: part("e"),
        },
        "rad" => {
            let degree = part("deg");
            let is_hidden = flag("degHide").unwrap_or(false);
            Kind::Root {
                degree: (!is_hidden).then_some(degree),
                body: part("e"),
            }
        }
        "nary" => {
            let op = sign("chr", '\u{222B}').unwrap_or('\u{222B}');
            Kind::Nary {
                op,
                limits: match value("limLoc").as_deref() {
                    Some("undOvr") => true,
                    Some(_) => false,
                    None => !is_integral(op),
                },
                sub: (!flag("subHide").unwrap_or(false)).then(|| part("sub")),
                sup: (!flag("supHide").unwrap_or(false)).then(|| part("sup")),
                body: part("e"),
            }
        }
        "d" => Kind::Fenced {
            open: sign("begChr", '('),
            close: sign("endChr", ')'),
            separator: sign("sepChr", '|'),
            grows: flag("grow").unwrap_or(true),
            items: e
                .children
                .iter()
                .filter(|c| c.name == "e")
                .map(row)
                .collect(),
        },
        "func" => Kind::Function {
            name: part("fName"),
            body: part("e"),
        },
        "limLow" | "limUpp" => Kind::Limit {
            upper: e.name == "limUpp",
            base: part("e"),
            limit: part("lim"),
        },
        "acc" => Kind::Accent {
            mark: sign("chr", '\u{302}').unwrap_or('\u{302}'),
            base: part("e"),
        },
        "bar" => Kind::Bar {
            over: value("pos").as_deref() == Some("top"),
            base: part("e"),
        },
        "groupChr" => Kind::Group {
            mark: sign("chr", '\u{23DF}').unwrap_or('\u{23DF}'),
            over: value("pos").as_deref() == Some("top"),
            base: part("e"),
        },
        "m" => matrix(e, properties),
        "eqArr" => Kind::Lines(
            e.children
                .iter()
                .filter(|c| c.name == "e")
                .map(row)
                .collect(),
        ),
        "borderBox" => Kind::Boxed {
            hidden: ["hideTop", "hideBot", "hideLeft", "hideRight"]
                .map(|n| flag(n).unwrap_or(false)),
            strikes: ["strikeH", "strikeV", "strikeBLTR", "strikeTLBR"]
                .map(|n| flag(n).unwrap_or(false)),
            base: part("e"),
        },
        "phant" => Kind::Phantom {
            shown: flag("show").unwrap_or(true),
            none: ["zeroWid", "zeroAsc", "zeroDesc"].map(|n| flag(n).unwrap_or(false)),
            base: part("e"),
        },
        _ => Kind::Unknown(e.raw.into()),
    };
    let look = properties.and_then(|p| p.child("ctrlPr"));
    let format = look.and_then(|c| c.children.first()).map(|c| c.raw.into());
    Node { kind, format }
}

fn matrix(e: &Element, properties: Option<&Element>) -> Kind {
    const MOST: usize = 64;
    let mut rows: Vec<Vec<Row>> = e
        .children
        .iter()
        .filter(|c| c.name == "mr")
        .map(|r| {
            r.children
                .iter()
                .filter(|c| c.name == "e")
                .take(MOST)
                .map(row)
                .collect()
        })
        .collect();
    let count = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    for r in &mut rows {
        r.resize(count, Vec::new());
    }
    let mut columns = Vec::new();
    let sets = properties.and_then(|p| p.child("mcs"));
    for set in sets.into_iter().flat_map(|s| &s.children) {
        let Some(p) = set.child("mcPr") else { continue };
        let times = p.val("count").and_then(|v| v.parse::<usize>().ok());
        let align = match p.val("mcJc").as_deref() {
            Some("left") => Align::Left,
            Some("right") => Align::Right,
            _ => Align::Center,
        };
        columns.extend(std::iter::repeat_n(align, times.unwrap_or(1).min(MOST)));
    }
    columns.resize(count, Align::Center);
    Kind::Matrix { columns, rows }
}

fn run(e: &Element) -> Node {
    let mut look = Look::default();
    let mut format = None;
    let mut text = String::new();
    for c in &e.children {
        match c.name {
            "t" => text.push_str(&c.text),
            // Both the look as mathematics and that of the letters are called
            // so; only the first has these names in it.
            "rPr" if is_math(c) => {
                look.words = c.flag("nor").unwrap_or(false);
                look.literal = c.flag("lit").unwrap_or(false);
                look.style = c.val("sty").map(|s| match s.as_str() {
                    "p" => Style::Plain,
                    "b" => Style::Bold,
                    "bi" => Style::BoldItalic,
                    _ => Style::Italic,
                });
                look.script = match c.val("scr").as_deref() {
                    Some("script") => Script::Script,
                    Some("fraktur") => Script::Fraktur,
                    Some("double-struck") => Script::DoubleStruck,
                    Some("sans-serif") => Script::SansSerif,
                    Some("monospace") => Script::Monospace,
                    _ => Script::Roman,
                };
            }
            "rPr" => format = Some(c.raw.into()),
            "tab" => text.push('\t'),
            _ => {}
        }
    }
    if look == Look::default()
        && let Some((plain, of)) = folded(&text)
    {
        (text, look) = (plain, of);
    }
    Node {
        kind: Kind::Text(Text { text, look }),
        format,
    }
}

fn is_math(e: &Element) -> bool {
    const NAMES: [&str; 6] = ["nor", "lit", "sty", "scr", "brk", "aln"];
    e.tag.starts_with("m:") || e.children.iter().any(|c| NAMES.contains(&c.name))
}

/// Whether XML cannot have it.
fn is_forbidden(c: char) -> bool {
    matches!(c, '\0'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
}

fn escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // It would be read as an end of line.
            '\r' => out.push_str("&#13;"),
            c if is_forbidden(c) => {}
            c => out.push(c),
        }
    }
}

fn write_row(out: &mut String, row: &Row, format: &str) {
    for n in row {
        write_node(out, n, format);
    }
}

fn write_node(out: &mut String, n: &Node, other: &str) {
    let format = n.format.as_deref().unwrap_or(other);
    let slot = |out: &mut String, name: &str, row: &Row| {
        let _ = write!(out, "<m:{name}>");
        write_row(out, row, other);
        let _ = write!(out, "</m:{name}>");
    };
    // The properties of a structure, with those of its own signs last.
    let start = |out: &mut String, name: &str, properties: &str| {
        let _ = write!(out, "<m:{name}><m:{name}Pr>{properties}");
        if !format.is_empty() {
            let _ = write!(out, "<m:ctrlPr>{format}</m:ctrlPr>");
        }
        let _ = write!(out, "</m:{name}Pr>");
    };
    let sign = |name: &str, c: Option<char>| {
        let mut value = String::new();
        escaped(&mut value, &c.map(String::from).unwrap_or_default());
        format!(r#"<m:{name} m:val="{value}"/>"#)
    };
    let on = |name: &str, is_on: bool| {
        if is_on {
            format!(r#"<m:{name} m:val="1"/>"#)
        } else {
            String::new()
        }
    };
    match &n.kind {
        Kind::Text(t) => {
            if t.text.chars().all(is_forbidden) {
                return;
            }
            out.push_str("<m:r>");
            let look = t.look;
            if look != Look::default() {
                out.push_str("<m:rPr>");
                out.push_str(&on("lit", look.literal));
                if look.words {
                    out.push_str("<m:nor/>");
                } else {
                    let script = match look.script {
                        Script::Roman => "",
                        Script::Script => "script",
                        Script::Fraktur => "fraktur",
                        Script::DoubleStruck => "double-struck",
                        Script::SansSerif => "sans-serif",
                        Script::Monospace => "monospace",
                    };
                    if !script.is_empty() {
                        let _ = write!(out, r#"<m:scr m:val="{script}"/>"#);
                    }
                    if let Some(style) = look.style {
                        let name = match style {
                            Style::Plain => "p",
                            Style::Bold => "b",
                            Style::Italic => "i",
                            Style::BoldItalic => "bi",
                        };
                        let _ = write!(out, r#"<m:sty m:val="{name}"/>"#);
                    }
                }
                out.push_str("</m:rPr>");
            }
            out.push_str(format);
            out.push_str(r#"<m:t xml:space="preserve">"#);
            escaped(out, &t.text);
            out.push_str("</m:t></m:r>");
        }
        Kind::Fraction { line, num, den } => {
            let kind = match line {
                FractionLine::Bar => "",
                FractionLine::None => r#"<m:type m:val="noBar"/>"#,
                FractionLine::Skewed => r#"<m:type m:val="skw"/>"#,
                FractionLine::Linear => r#"<m:type m:val="lin"/>"#,
            };
            start(out, "f", kind);
            slot(out, "num", num);
            slot(out, "den", den);
            out.push_str("</m:f>");
        }
        Kind::Script { base, sub, sup } => {
            let name = match (sub, sup) {
                (Some(_), Some(_)) => "sSubSup",
                (_, None) => "sSub",
                _ => "sSup",
            };
            start(out, name, "");
            slot(out, "e", base);
            if let Some(sub) = sub {
                slot(out, "sub", sub);
            } else if sup.is_none() {
                slot(out, "sub", &Vec::new());
            }
            if let Some(sup) = sup {
                slot(out, "sup", sup);
            }
            let _ = write!(out, "</m:{name}>");
        }
        Kind::Before { sub, sup, base } => {
            start(out, "sPre", "");
            slot(out, "sub", sub);
            slot(out, "sup", sup);
            slot(out, "e", base);
            out.push_str("</m:sPre>");
        }
        Kind::Root { degree, body } => {
            start(out, "rad", &on("degHide", degree.is_none()));
            slot(out, "deg", degree.as_ref().unwrap_or(&Vec::new()));
            slot(out, "e", body);
            out.push_str("</m:rad>");
        }
        Kind::Nary {
            op,
            limits,
            sub,
            sup,
            body,
        } => {
            let place = if *limits { "undOvr" } else { "subSup" };
            let properties = format!(
                r#"{}<m:limLoc m:val="{place}"/>{}{}"#,
                sign("chr", Some(*op)),
                on("subHide", sub.is_none()),
                on("supHide", sup.is_none())
            );
            start(out, "nary", &properties);
            slot(out, "sub", sub.as_ref().unwrap_or(&Vec::new()));
            slot(out, "sup", sup.as_ref().unwrap_or(&Vec::new()));
            slot(out, "e", body);
            out.push_str("</m:nary>");
        }
        Kind::Fenced {
            open,
            close,
            separator,
            grows,
            items,
        } => {
            let mut properties = String::new();
            for (name, c, usual) in [
                ("begChr", open, '('),
                ("sepChr", separator, '|'),
                ("endChr", close, ')'),
            ] {
                if *c != Some(usual) {
                    properties += &sign(name, *c);
                }
            }
            if !grows {
                properties += r#"<m:grow m:val="0"/>"#;
            }
            start(out, "d", &properties);
            for item in items {
                slot(out, "e", item);
            }
            if items.is_empty() {
                slot(out, "e", &Vec::new());
            }
            out.push_str("</m:d>");
        }
        Kind::Function { name, body } => {
            start(out, "func", "");
            slot(out, "fName", name);
            slot(out, "e", body);
            out.push_str("</m:func>");
        }
        Kind::Limit { upper, base, limit } => {
            let name = if *upper { "limUpp" } else { "limLow" };
            start(out, name, "");
            slot(out, "e", base);
            slot(out, "lim", limit);
            let _ = write!(out, "</m:{name}>");
        }
        Kind::Accent { mark, base } => {
            start(out, "acc", &sign("chr", Some(*mark)));
            slot(out, "e", base);
            out.push_str("</m:acc>");
        }
        Kind::Bar { over, base } => {
            let place = if *over { "top" } else { "bot" };
            start(out, "bar", &format!(r#"<m:pos m:val="{place}"/>"#));
            slot(out, "e", base);
            out.push_str("</m:bar>");
        }
        Kind::Group { mark, over, base } => {
            let places = if *over {
                r#"<m:pos m:val="top"/><m:vertJc m:val="bot"/>"#
            } else {
                ""
            };
            start(out, "groupChr", &(sign("chr", Some(*mark)) + places));
            slot(out, "e", base);
            out.push_str("</m:groupChr>");
        }
        Kind::Matrix { columns, rows } => {
            let mut properties = String::from("<m:mcs>");
            for same in columns.chunk_by(|a, b| a == b) {
                let name = match same[0] {
                    Align::Left => "left",
                    Align::Center => "center",
                    Align::Right => "right",
                };
                let _ = write!(
                    properties,
                    r#"<m:mc><m:mcPr><m:count m:val="{}"/><m:mcJc m:val="{name}"/></m:mcPr></m:mc>"#,
                    same.len()
                );
            }
            start(out, "m", &(properties + "</m:mcs>"));
            for r in rows {
                out.push_str("<m:mr>");
                for cell in r {
                    slot(out, "e", cell);
                }
                out.push_str("</m:mr>");
            }
            out.push_str("</m:m>");
        }
        Kind::Lines(rows) => {
            start(out, "eqArr", "");
            for r in rows {
                slot(out, "e", r);
            }
            out.push_str("</m:eqArr>");
        }
        Kind::Boxed {
            hidden,
            strikes,
            base,
        } => {
            let names = [
                "hideTop",
                "hideBot",
                "hideLeft",
                "hideRight",
                "strikeH",
                "strikeV",
                "strikeBLTR",
                "strikeTLBR",
            ];
            let set = names.iter().zip(hidden.iter().chain(strikes));
            let properties: String = set.map(|(n, s)| on(n, *s)).collect();
            start(out, "borderBox", &properties);
            slot(out, "e", base);
            out.push_str("</m:borderBox>");
        }
        Kind::Phantom { shown, none, base } => {
            let mut properties = String::new();
            if !shown {
                properties += r#"<m:show m:val="0"/>"#;
            }
            for (name, is_on) in ["zeroWid", "zeroAsc", "zeroDesc"].iter().zip(none) {
                properties += &on(name, *is_on);
            }
            start(out, "phant", &properties);
            slot(out, "e", base);
            out.push_str("</m:phant>");
        }
        Kind::Unknown(markup) => out.push_str(markup),
    }
}
