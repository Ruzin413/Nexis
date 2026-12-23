//! Ink as Office keeps it in a part of its own: InkML, of W3C.

use std::collections::HashMap;
use std::fmt::Write;

use ed_render::Point;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::ink::{InkPoint, InkStroke, Nib, USUAL_PRESSURE};

/// Steps of 1/1000 cm in a pixel.
const STEPS: f32 = 2540.0 / 96.0;
const PRESSED: f32 = 32767.0;
const MOST_POINTS: usize = 4_000_000;

/// The part for these lines, measured from `corner`.
pub fn write_ink(strokes: &[InkStroke], corner: Point) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<inkml:ink xmlns:inkml="http://www.w3.org/2003/InkML"><inkml:definitions><inkml:context xml:id="ctx0"><inkml:inkSource xml:id="inkSrc0"><inkml:traceFormat><inkml:channel name="X" type="integer" min="-2.14748E9" max="2.14748E9" units="cm"/><inkml:channel name="Y" type="integer" min="-2.14748E9" max="2.14748E9" units="cm"/><inkml:channel name="F" type="integer" max="32767" units="dev"/></inkml:traceFormat><inkml:channelProperties><inkml:channelProperty channel="X" name="resolution" value="1000" units="1/cm"/><inkml:channelProperty channel="Y" name="resolution" value="1000" units="1/cm"/><inkml:channelProperty channel="F" name="resolution" value="0" units="1/dev"/></inkml:channelProperties></inkml:inkSource></inkml:context>"#,
    );
    let mut nibs: Vec<Nib> = Vec::new();
    let mut of = Vec::with_capacity(strokes.len());
    for s in strokes {
        let known = nibs.iter().position(|n| *n == s.nib);
        of.push(known.unwrap_or(nibs.len()));
        if known.is_none() {
            nibs.push(s.nib);
        }
    }
    let property = |out: &mut String, name: &str, value: &str| {
        let units = match name {
            "width" | "height" => r#" units="cm""#,
            _ => "",
        };
        let _ = write!(
            out,
            r#"<inkml:brushProperty name="{name}" value="{value}"{units}/>"#
        );
    };
    for (i, n) in nibs.iter().enumerate() {
        let _ = write!(out, r#"<inkml:brush xml:id="br{i}">"#);
        let cm = |px: f32| format!("{:.5}", px * STEPS / 1000.0);
        property(&mut out, "width", &cm(n.width));
        property(&mut out, "height", &cm(n.height));
        property(&mut out, "color", &format!("#{:06X}", n.color & 0xFF_FFFF));
        if n.alpha < 255 {
            property(&mut out, "transparency", &(255 - n.alpha).to_string());
        }
        if n.flat {
            property(&mut out, "tip", "rectangle");
        }
        if n.marks {
            property(&mut out, "rasterOp", "maskPen");
        }
        out.push_str("</inkml:brush>");
    }
    out.push_str("</inkml:definitions>");
    for (s, brush) in strokes.iter().zip(of) {
        if s.points.is_empty() {
            continue;
        }
        let _ = write!(
            out,
            r##"<inkml:trace contextRef="#ctx0" brushRef="#br{brush}">"##
        );
        for (i, p) in s.points.iter().enumerate() {
            let step = |v: f32, from: f32| ((v - from) * STEPS).round() as i64;
            let _ = write!(
                out,
                "{}{} {} {}",
                if i == 0 { "" } else { "," },
                step(p.at.x, corner.x),
                step(p.at.y, corner.y),
                (p.pressure.clamp(0.0, 1.0) * PRESSED).round() as i64,
            );
        }
        out.push_str("</inkml:trace>");
    }
    out.push_str("</inkml:ink>");
    out
}

/// What a number of a trace means.
#[derive(Clone, Copy)]
enum Channel {
    /// Times this in pixels.
    X(f32),
    Y(f32),
    /// Times this from 0 to 1.
    Force(f32),
    Other,
}

#[derive(Clone, Default)]
struct Source {
    channels: Vec<Channel>,
}

/// Pixels in a unit of length.
fn pixels(unit: &str) -> f32 {
    match unit {
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "in" => 96.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "m" => 9600.0 / 2.54,
        _ => 1.0 / STEPS,
    }
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        let key: &str = a.key.as_ref();
        let own = key.rsplit_once(':').map_or(key, |k| k.1);
        let value = a.normalized_value(quick_xml::XmlVersion::Implicit1_0);
        (own == name).then(|| value.ok().map(|v| v.into_owned()))?
    })
}

/// The lines of a part with ink, in pixels from its corner. `None` when it is
/// damaged.
pub fn read_ink(xml: &str) -> Option<Vec<InkStroke>> {
    let mut reader = Reader::from_str(xml);
    let mut sources: HashMap<String, Source> = HashMap::new();
    let mut brushes: HashMap<String, Nib> = HashMap::new();
    let mut source = (String::new(), Source::default());
    let mut brush = (String::new(), Nib::pen(0, 1.0));
    let mut trace: Option<(Source, Nib)> = None;
    let mut text = String::new();
    let mut out = Vec::new();
    let mut room = MOST_POINTS;
    loop {
        let event = reader.read_event().ok()?;
        let whole = matches!(event, Event::Empty(_));
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let get = |name: &str| attr(e, name);
                let number = |name: &str| get(name)?.parse::<f32>().ok().filter(|v| v.is_finite());
                match e.local_name().as_ref() {
                    "context" => source = (get("id").unwrap_or_default(), Source::default()),
                    "channel" => {
                        let unit = pixels(&get("units").unwrap_or_default());
                        source.1.channels.push(match get("name").as_deref() {
                            Some("X") => Channel::X(unit),
                            Some("Y") => Channel::Y(unit),
                            Some("F") => {
                                let most = number("max").filter(|m| *m > 0.0);
                                Channel::Force(1.0 / most.unwrap_or(PRESSED))
                            }
                            _ => Channel::Other,
                        });
                    }
                    "channelProperty" if get("name").as_deref() == Some("resolution") => {
                        let per = number("value").filter(|v| *v > 0.0);
                        let unit = get("units").unwrap_or_default();
                        let unit = pixels(unit.strip_prefix("1/").unwrap_or(&unit));
                        let of = get("channel").unwrap_or_default();
                        for c in &mut source.1.channels {
                            match (c, of.as_str(), per) {
                                (Channel::X(f), "X", Some(per))
                                | (Channel::Y(f), "Y", Some(per)) => *f = unit / per,
                                _ => {}
                            }
                        }
                    }
                    "brush" => brush = (get("id").unwrap_or_default(), Nib::pen(0, 1.0)),
                    "brushProperty" => {
                        let value = get("value").unwrap_or_default();
                        let long = || {
                            let v = number("value").filter(|v| *v > 0.0)?;
                            let unit = get("units").unwrap_or("cm".into());
                            Some((v * pixels(&unit)).clamp(0.1, 1000.0))
                        };
                        let nib = &mut brush.1;
                        match get("name").unwrap_or_default().as_str() {
                            "width" => nib.width = long().unwrap_or(nib.width),
                            "height" => nib.height = long().unwrap_or(nib.height),
                            "color" => {
                                let hex = value.strip_prefix('#').unwrap_or(&value);
                                nib.color = u32::from_str_radix(hex, 16).unwrap_or(0) & 0xFF_FFFF;
                            }
                            "transparency" => nib.alpha = 255 - value.parse::<u8>().unwrap_or(0),
                            "tip" => nib.flat = value == "rectangle",
                            "rasterOp" => nib.marks = value == "maskPen",
                            _ => {}
                        }
                    }
                    "trace" => {
                        let id = |name| {
                            let id = get(name).unwrap_or_default();
                            id.strip_prefix('#').map(str::to_string).unwrap_or(id)
                        };
                        let of = sources.get(&id("contextRef")).cloned();
                        let nib = brushes.get(&id("brushRef")).copied();
                        text.clear();
                        trace = Some((
                            of.unwrap_or_else(|| source.1.clone()),
                            nib.unwrap_or(brush.1),
                        ));
                    }
                    _ => {}
                }
                if whole {
                    let name = e.local_name();
                    if name.as_ref() == "brush" {
                        brushes.insert(brush.0.clone(), brush.1);
                    }
                    if name.as_ref() == "trace" {
                        trace = None;
                    }
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "context" => {
                    sources.insert(source.0.clone(), source.1.clone());
                }
                "brush" => {
                    brushes.insert(brush.0.clone(), brush.1);
                }
                "trace" => {
                    if let Some((of, nib)) = trace.take() {
                        let points = decode(&text, &of.channels, &mut room)?;
                        if !points.is_empty() {
                            out.push(InkStroke { nib, points });
                        }
                    }
                }
                _ => {}
            },
            // The apostrophe can be written as a reference.
            Event::GeneralRef(r) if trace.is_some() => {
                let name = r.xml10_content();
                match (r.resolve_char_ref().ok()?, name.as_ref()) {
                    (Some(c), _) => text.push(c),
                    (_, "apos") => text.push('\''),
                    (_, "quot") => text.push('"'),
                    _ => return None,
                }
            }
            Event::Text(t) if trace.is_some() => text.push_str(&t.xml10_content()),
            Event::Eof => break,
            _ => {}
        }
    }
    Some(out)
}

/// How a number follows from those before it.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Itself,
    Step,
    StepOfStep,
}

/// The points of a trace. `room` is how many more there may be.
fn decode(text: &str, channels: &[Channel], room: &mut usize) -> Option<Vec<InkPoint>> {
    let unit = 1.0 / STEPS;
    let usual = [Channel::X(unit), Channel::Y(unit)];
    let channels = if channels.is_empty() {
        &usual
    } else {
        channels
    };
    let mut state = vec![(Way::Itself, 0f64, 0f64); channels.len()];
    let mut out = Vec::new();
    for point in text.split(',') {
        let mut rest = point.trim();
        if rest.is_empty() {
            continue;
        }
        *room = room.checked_sub(1)?;
        let mut p = InkPoint {
            at: Point::new(0.0, 0.0),
            pressure: USUAL_PRESSURE,
        };
        for (channel, (way, last, step)) in channels.iter().zip(&mut state) {
            rest = rest.trim_start();
            for (sign, to) in [
                ('!', Way::Itself),
                ('\'', Way::Step),
                ('"', Way::StepOfStep),
            ] {
                if let Some(after) = rest.strip_prefix(sign) {
                    (*way, rest) = (to, after.trim_start());
                }
            }
            // As the one before.
            if let Some(after) = rest.strip_prefix(['*', '?']) {
                rest = after;
            } else {
                let (value, after) = number(rest)?;
                rest = after;
                let before = *last;
                *last = match way {
                    Way::Itself => value,
                    Way::Step => before + value,
                    Way::StepOfStep => before + *step + value,
                };
                *step = *last - before;
            }
            let v = *last as f32;
            if !v.is_finite() {
                return None;
            }
            match channel {
                Channel::X(f) => p.at.x = v * f,
                Channel::Y(f) => p.at.y = v * f,
                Channel::Force(f) => p.pressure = (v * f).clamp(0.0, 1.0),
                Channel::Other => {}
            }
        }
        out.push(p);
    }
    Some(out)
}

/// The number that `text` begins with. A sign ends the one before it.
fn number(text: &str) -> Option<(f64, &str)> {
    let end = text
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && matches!(c, '-' | '+'))))
        .map_or(text.len(), |(i, _)| i);
    Some((text[..end].parse().ok()?, &text[end..]))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn what_is_written_is_read_again() {
        let mut pressed = InkPoint::new(100.0, 40.0);
        pressed.pressure = 0.25;
        let all = [
            InkStroke {
                nib: Nib::pen(0xE7_1224, 2.0),
                points: vec![InkPoint::new(10.0, 20.0), pressed],
            },
            InkStroke {
                nib: Nib::highlighter(0xFF_FC00, 16.0),
                points: vec![InkPoint::new(15.0, 25.0)],
            },
        ];
        let read = read_ink(&write_ink(&all, Point::new(10.0, 20.0))).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[1].nib.color, 0xFF_FC00);
        assert_eq!((read[1].nib.alpha, read[1].nib.flat), (128, true));
        assert!(read[1].nib.marks && !read[0].nib.marks);
        assert!((read[0].nib.width - 2.0).abs() < 0.001);
        let p = read[0].points[1];
        assert!((p.at.x - 90.0).abs() < 0.03 && (p.at.y - 20.0).abs() < 0.03);
        assert!((p.pressure - 0.25).abs() < 0.001);
    }

    /// The ways to write numbers that the standard has.
    #[test]
    fn steps_from_one_point_to_the_next() {
        let one = [Channel::X(1.0), Channel::Y(1.0), Channel::Force(0.001)];
        let read = |text: &str| {
            let points = decode(text, &one, &mut 100).unwrap();
            let all = points.iter().map(|p| (p.at.x, p.at.y));
            all.collect::<Vec<_>>()
        };
        assert_eq!(read("1 2 5, 4 6 5"), [(1.0, 2.0), (4.0, 6.0)]);
        // As Office writes: the first itself, then steps.
        let steps = "1 0 24575,'0'0'0,3-4 0,-1 2-10";
        assert_eq!(
            read(steps),
            [(1.0, 0.0), (1.0, 0.0), (4.0, -4.0), (3.0, -2.0)]
        );
        // The example of the standard: 1125 18432,'23'43,"7"-8,3-5,7 -3.
        let two = [Channel::X(1.0), Channel::Y(1.0)];
        let points = decode("1125 18432,'23'43,\"7\"-8,3-5,7 -3", &two, &mut 100).unwrap();
        let all: Vec<_> = points.iter().map(|p| (p.at.x, p.at.y)).collect();
        assert_eq!(
            all,
            [
                (1125.0, 18432.0),
                (1148.0, 18475.0),
                (1178.0, 18510.0),
                (1211.0, 18540.0),
                (1251.0, 18567.0)
            ]
        );
        assert!(decode("a b", &two, &mut 100).is_none());
        assert!(decode("1 1,2 2", &two, &mut 1).is_none());
    }

    proptest! {
        #[test]
        fn nothing_makes_it_panic(text in "\\PC{0,200}", bytes in "[-0-9'\"!*?, .]{0,80}") {
            let _ = read_ink(&text);
            let xml = format!("<ink><trace>{bytes}</trace></ink>");
            let _ = read_ink(&xml);
        }
    }
}
