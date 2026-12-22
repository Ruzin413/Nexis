//! Annotations: reading them, adding marks, notes and drawings, and making
//! the pictures that show them.

use std::fmt::Write;

use crate::Error;
use crate::document::{Document, Rect, text_string};
use crate::matrix::Point;
use crate::object::{Dict, Object, Stream};

/// Most annotations of one page that are looked at.
pub(crate) const MAX_ANNOTATIONS: usize = 20_000;
const MAX_POINTS: usize = 1_000_000;
/// The side of the picture of a note, in page units.
const NOTE_SIZE: f64 = 20.0;

pub(crate) const HIDDEN: i64 = 2;
pub(crate) const PRINT: i64 = 4;
pub(crate) const NO_VIEW: i64 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Highlight,
    Underline,
    StrikeOut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnnotationKind {
    Mark(Mark),
    /// A sticky note.
    Note,
    /// Drawn by hand.
    Ink,
    /// Something this crate shows but does not make, by its PDF name.
    Other(String),
}

/// An annotation of a page. Form fields, links and the windows of notes are
/// not among them.
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    /// Stays the same as long as the document is open, also in its clones.
    pub id: u32,
    pub kind: AnnotationKind,
    /// In page units, like everything here: y grows upwards.
    pub rect: Rect,
    /// Red, green and blue from 0 to 1.
    pub color: Option<[f64; 3]>,
    pub author: String,
    pub text: String,
}

/// How a new annotation looks and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// Red, green and blue from 0 to 1.
    pub color: [f64; 3],
    /// From 0 to 1.
    pub opacity: f64,
    pub author: String,
    pub text: String,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: [1.0, 0.85, 0.0],
            opacity: 1.0,
            author: String::new(),
            text: String::new(),
        }
    }
}

/// A text string object: plain where that is enough, else UTF-16.
pub(crate) fn text_object(text: &str) -> Object {
    let is_plain = |b: u8| matches!(b, b'\n' | b'\r' | b'\t' | b' '..=b'~');
    if text.bytes().all(is_plain) {
        return Object::String(text.as_bytes().to_vec());
    }
    let mut out = vec![0xfe, 0xff];
    out.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(out)
}

/// The time now as PDF writes it.
fn date() -> Object {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let seconds = now.map_or(0, |now| now.as_secs());
    Object::String(date_text(seconds).into_bytes())
}

fn date_text(seconds: u64) -> String {
    let (mut day, second) = (seconds / 86_400, seconds % 86_400);
    let is_leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let mut year = 1970;
    loop {
        let days = if is_leap(year) { 366 } else { 365 };
        if day < days {
            break;
        }
        day -= days;
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for days in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < days {
            break;
        }
        day -= days;
        month += 1;
    }
    let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
    format!(
        "D:{year:04}{month:02}{:02}{hour:02}{minute:02}{second:02}Z",
        day + 1
    )
}

/// The box around points, larger by `more`.
fn around(points: impl Iterator<Item = Point>, more: f64) -> Option<Rect> {
    let boxes = points.map(|[x, y]| Rect {
        x0: x - more,
        y0: y - more,
        x1: x + more,
        y1: y + more,
    });
    boxes.reduce(|a, b| crate::raster::union(&a, &b))
}

pub(crate) fn color_operator(color: &[f64], stroke: bool) -> Option<String> {
    let word = match (color.len(), stroke) {
        (1, false) => "g",
        (1, true) => "G",
        (3, false) => "rg",
        (3, true) => "RG",
        (4, false) => "k",
        (4, true) => "K",
        _ => return None,
    };
    let mut out = String::new();
    for value in color {
        let _ = write!(out, "{value:.4} ");
    }
    Some(out + word + "\n")
}

impl Document {
    /// The dictionaries of a page's annotations, with their numbers.
    pub(crate) fn annotation_dicts(&self, page: &Dict) -> Vec<(Option<u32>, Dict)> {
        let list = self.lookup(page, "Annots").unwrap_or(Object::Null);
        let list = list.as_array().unwrap_or_default().iter();
        let read = |object: &Object| {
            let number = object.as_reference().map(|reference| reference.number);
            match self.resolve(object) {
                Ok(Object::Dict(dict)) => Some((number, dict)),
                _ => None,
            }
        };
        list.take(MAX_ANNOTATIONS).filter_map(read).collect()
    }

    pub(crate) fn text_of(&self, dict: &Dict, key: &str) -> String {
        let value = self.lookup(dict, key).unwrap_or(Object::Null);
        value.as_string().map(text_string).unwrap_or_default()
    }

    /// The annotations of the page at `index` that a list of comments shows.
    pub fn annotations(&self, index: usize) -> Result<Vec<Annotation>, Error> {
        let page = self.page(index)?;
        let mut out = Vec::new();
        for (number, dict) in self.annotation_dicts(&page.dict) {
            let subtype = self.lookup(&dict, "Subtype").unwrap_or(Object::Null);
            let kind = match subtype.as_name().unwrap_or_default() {
                b"Widget" | b"Link" | b"Popup" | b"" => continue,
                b"Highlight" => AnnotationKind::Mark(Mark::Highlight),
                b"Underline" => AnnotationKind::Mark(Mark::Underline),
                b"StrikeOut" => AnnotationKind::Mark(Mark::StrikeOut),
                b"Text" => AnnotationKind::Note,
                b"Ink" => AnnotationKind::Ink,
                other => AnnotationKind::Other(String::from_utf8_lossy(other).into_owned()),
            };
            let rect = self.lookup(&dict, "Rect").unwrap_or(Object::Null);
            let (Some(id), Some(rect)) = (number, self.rect(&rect)) else {
                continue;
            };
            let color = self.lookup(&dict, "C").unwrap_or(Object::Null);
            let color = self.numbers_of(&color, 3).and_then(|v| v.try_into().ok());
            out.push(Annotation {
                id,
                kind,
                rect,
                color,
                author: self.text_of(&dict, "T"),
                text: self.text_of(&dict, "Contents"),
            });
        }
        Ok(out)
    }

    /// Marks text. `lines` are the boxes of the marked parts, one for each
    /// line, in page units. Gives the id of the new annotation.
    pub fn add_mark(
        &mut self,
        page: usize,
        mark: Mark,
        lines: &[Rect],
        style: &Style,
    ) -> Result<u32, Error> {
        let corners = |r: &Rect| [[r.x0, r.y1], [r.x1, r.y1], [r.x0, r.y0], [r.x1, r.y0]];
        let points: Vec<Point> = lines.iter().flat_map(corners).collect();
        let name = match mark {
            Mark::Highlight => "Highlight",
            Mark::Underline => "Underline",
            Mark::StrikeOut => "StrikeOut",
        };
        let rect = around(points.iter().copied(), 1.0).ok_or(Error::EmptyAnnotation)?;
        let mut dict = Dict::default();
        let points: Vec<f64> = points.into_iter().flatten().collect();
        dict.set("QuadPoints", Object::numbers(&points));
        self.add_annotation(page, name, rect, dict, style)
    }

    /// Adds a sticky note with its top left corner at `at`.
    pub fn add_note(&mut self, page: usize, at: [f64; 2], style: &Style) -> Result<u32, Error> {
        let rect = Rect {
            x0: at[0],
            y0: at[1] - NOTE_SIZE,
            x1: at[0] + NOTE_SIZE,
            y1: at[1],
        };
        let mut dict = Dict::default();
        dict.set("Name", Object::name("Comment"));
        self.add_annotation(page, "Text", rect, dict, style)
    }

    /// Adds lines drawn by hand, `width` wide.
    pub fn add_ink(
        &mut self,
        page: usize,
        lines: &[Vec<[f64; 2]>],
        width: f64,
        style: &Style,
    ) -> Result<u32, Error> {
        let width = if width.is_finite() {
            width.max(0.1)
        } else {
            1.0
        };
        let lines: Vec<&Vec<Point>> = lines.iter().filter(|line| !line.is_empty()).collect();
        let points = lines.iter().flat_map(|line| line.iter().copied());
        let rect = around(points, width / 2.0 + 1.0).ok_or(Error::EmptyAnnotation)?;
        let list = lines.iter().map(|line| {
            let flat: Vec<f64> = line.iter().flatten().copied().collect();
            Object::numbers(&flat)
        });
        let mut border = Dict::default();
        border.set("W", Object::Real(width));
        let mut dict = Dict::default();
        dict.set("InkList", Object::Array(list.collect()));
        dict.set("BS", Object::Dict(border));
        self.add_annotation(page, "Ink", rect, dict, style)
    }

    fn add_annotation(
        &mut self,
        page: usize,
        subtype: &str,
        rect: Rect,
        mut dict: Dict,
        style: &Style,
    ) -> Result<u32, Error> {
        let sides = [rect.x0, rect.y0, rect.x1, rect.y1];
        if !sides.iter().all(|side| side.is_finite()) {
            return Err(Error::EmptyAnnotation);
        }
        let page_number = self.page_number(page)?;
        dict.set("Type", Object::name("Annot"));
        dict.set("Subtype", Object::name(subtype));
        dict.set("Rect", Object::numbers(&sides));
        dict.set("P", Object::reference(page_number));
        dict.set(
            "C",
            Object::numbers(&style.color.map(|v| v.clamp(0.0, 1.0))),
        );
        if style.opacity < 1.0 {
            dict.set("CA", Object::Real(style.opacity.clamp(0.0, 1.0)));
        }
        // Notes keep their size and stay upright.
        let flags = if subtype == "Text" {
            PRINT | 8 | 16
        } else {
            PRINT
        };
        dict.set("F", Object::Int(flags));
        let now = date();
        dict.set("CreationDate", now.clone());
        dict.set("M", now);
        if !style.author.is_empty() {
            dict.set("T", text_object(&style.author));
        }
        dict.set("Contents", text_object(&style.text));
        self.set_appearance(&mut dict);
        let object = self.add(Object::Dict(dict));
        let id = object
            .as_reference()
            .map_or(0, |reference| reference.number);
        self.change_annotations(page, |list| list.push(object))?;
        Ok(id)
    }

    fn set_appearance(&mut self, dict: &mut Dict) {
        if let Some(stream) = self.appearance(dict) {
            let mut appearance = Dict::default();
            appearance.set("N", self.add(Object::Stream(stream)));
            dict.set("AP", Object::Dict(appearance));
        }
    }

    /// Changes the list of a page's annotations, wherever it stands.
    fn change_annotations(
        &mut self,
        page: usize,
        change: impl FnOnce(&mut Vec<Object>),
    ) -> Result<(), Error> {
        let number = self.page_number(page)?;
        let Object::Dict(mut dict) = self.object(number)? else {
            return Err(Error::Damaged("a page is missing"));
        };
        let old = dict.get("Annots").cloned().unwrap_or(Object::Null);
        let list = self.resolve(&old).unwrap_or(Object::Null);
        let mut list = list.as_array().unwrap_or_default().to_vec();
        change(&mut list);
        let list = Object::Array(list);
        match old.as_reference() {
            Some(reference) => self.replace(reference.number, list),
            None => {
                dict.set("Annots", list);
                self.replace(number, Object::Dict(dict));
            }
        }
        Ok(())
    }

    fn annotation_dict(&self, id: u32) -> Result<Dict, Error> {
        match self.object(id)? {
            Object::Dict(dict) if dict.get("Subtype").is_some() => Ok(dict),
            _ => Err(Error::NoSuchAnnotation),
        }
    }

    /// Changes what an annotation says.
    pub fn set_annotation_text(&mut self, id: u32, text: &str) -> Result<(), Error> {
        let mut dict = self.annotation_dict(id)?;
        dict.set("Contents", text_object(text));
        // A formatted copy would go on saying the old text.
        dict.remove("RC");
        dict.set("M", date());
        self.replace(id, Object::Dict(dict));
        Ok(())
    }

    /// Changes the colour of a mark, a note or a drawing.
    pub fn set_annotation_color(&mut self, id: u32, color: [f64; 3]) -> Result<(), Error> {
        let mut dict = self.annotation_dict(id)?;
        dict.set("C", Object::numbers(&color.map(|v| v.clamp(0.0, 1.0))));
        dict.set("M", date());
        self.set_appearance(&mut dict);
        self.replace(id, Object::Dict(dict));
        Ok(())
    }

    /// Takes an annotation off its page, with its window and the answers to
    /// it.
    pub fn remove_annotation(&mut self, page: usize, id: u32) -> Result<(), Error> {
        let dicts = self.annotation_dicts(&self.page(page)?.dict);
        if !dicts.iter().any(|(number, _)| *number == Some(id)) {
            return Err(Error::NoSuchAnnotation);
        }
        let mut gone = vec![id];
        // Answers can have answers, and come after what they answer or before.
        loop {
            let count = gone.len();
            for (number, dict) in &dicts {
                let refers = |key: &str| {
                    let target = dict.get(key).and_then(Object::as_reference);
                    target.is_some_and(|target| gone.contains(&target.number))
                };
                let is_popup = dict.get("Subtype").is_some_and(|v| v.is_name("Popup"));
                if let Some(number) = number
                    && !gone.contains(number)
                    && (refers("IRT") || is_popup && refers("Parent"))
                {
                    gone.push(*number);
                }
            }
            if gone.len() == count {
                break;
            }
        }
        self.change_annotations(page, |list| {
            list.retain(|item| {
                let number = item.as_reference().map(|reference| reference.number);
                number.is_none_or(|number| !gone.contains(&number))
            });
        })
    }

    /// The four-cornered parts of a mark: top left, top right, bottom left
    /// and bottom right.
    fn quads(&self, dict: &Dict) -> Vec<[Point; 4]> {
        let points = self.lookup(dict, "QuadPoints").unwrap_or(Object::Null);
        let count = points.as_array().map_or(0, <[Object]>::len);
        let points = self.numbers_of(&points, count.min(MAX_POINTS));
        let points = points.unwrap_or_default();
        points.as_chunks::<2>().0.as_chunks::<4>().0.to_vec()
    }

    /// Draws a kind of annotation that has no picture of its own yet.
    pub(crate) fn appearance(&self, dict: &Dict) -> Option<Stream> {
        let get = |key: &str| self.lookup(dict, key).unwrap_or(Object::Null);
        let rect = self.rect(&get("Rect"))?;
        let color = |key: &str| {
            let color = get(key);
            let count = color.as_array()?.len();
            self.numbers_of(&color, count)
        };
        let own = color("C");
        let width = {
            let style = get("BS");
            let width = style.as_dict().and_then(|style| {
                let width = self.lookup(style, "W").ok()?;
                width.as_number()
            });
            let border = get("Border");
            let border = border
                .as_array()
                .and_then(|border| border.get(2)?.as_number());
            width.or(border).unwrap_or(1.0).clamp(0.0, 1000.0)
        };
        let mut out = String::new();
        let mut multiply = false;
        let subtype = get("Subtype");
        match subtype.as_name()? {
            b"Highlight" => {
                multiply = true;
                out += &color_operator(&own.unwrap_or(vec![1.0, 1.0, 0.0]), false)?;
                for [a, b, c, d] in self.quads(dict) {
                    // Around the corners, whatever their order.
                    let _ = writeln!(
                        out,
                        "{:.3} {:.3} m {:.3} {:.3} l {:.3} {:.3} l {:.3} {:.3} l h f",
                        a[0], a[1], b[0], b[1], d[0], d[1], c[0], c[1]
                    );
                }
            }
            kind @ (b"Underline" | b"StrikeOut" | b"Squiggly") => {
                out += &color_operator(&own.unwrap_or(vec![0.0]), true)?;
                let height = if kind == b"StrikeOut" { 0.4 } else { 0.1 };
                for [a, b, c, d] in self.quads(dict) {
                    let at = |low: Point, high: Point| {
                        [0, 1].map(|i| low[i] + (high[i] - low[i]) * height)
                    };
                    let (from, to) = (at(c, a), at(d, b));
                    let size = (a[0] - c[0]).hypot(a[1] - c[1]);
                    let _ = writeln!(
                        out,
                        "{:.3} w {:.3} {:.3} m {:.3} {:.3} l S",
                        (size / 14.0).max(0.5),
                        from[0],
                        from[1],
                        to[0],
                        to[1]
                    );
                }
            }
            b"Ink" => {
                out += &color_operator(&own.unwrap_or(vec![0.0]), true)?;
                let _ = writeln!(out, "{width:.3} w 1 J 1 j");
                let lines = get("InkList");
                for line in lines.as_array()? {
                    let line = self.resolve(line).ok()?;
                    let count = line.as_array()?.len().min(MAX_POINTS) & !1;
                    let points = self.numbers_of(&line, count)?;
                    let points = points.as_chunks::<2>().0;
                    let first = points.first()?;
                    let _ = write!(out, "{:.3} {:.3} m ", first[0], first[1]);
                    // A single point becomes a dot.
                    let rest = if points.len() > 1 {
                        &points[1..]
                    } else {
                        points
                    };
                    for [x, y] in rest {
                        let _ = writeln!(out, "{x:.3} {y:.3} l");
                    }
                    out += "S\n";
                }
            }
            b"Text" => {
                let (x, y) = (rect.x0, rect.y1 - NOTE_SIZE);
                let _ = writeln!(out, "1 0 0 1 {x:.3} {y:.3} cm 0.2 G 0.8 w 1 j");
                out += &color_operator(&own.unwrap_or(vec![1.0, 0.85, 0.0]), false)?;
                out += "2 18 m 18 18 l 18 6 l 10 6 l 5 1.5 l 5 6 l 2 6 l h B\n\
                        5 14.5 m 15 14.5 l 5 12 m 15 12 l 5 9.5 m 12 9.5 l S\n";
            }
            kind @ (b"Square" | b"Circle") => {
                let fill = color("IC").filter(|color| !color.is_empty());
                let line = own.filter(|color| !color.is_empty() && width > 0.0);
                if let Some(fill) = &fill {
                    out += &color_operator(fill, false)?;
                }
                if let Some(line) = &line {
                    out += &color_operator(line, true)?;
                    let _ = writeln!(out, "{width:.3} w");
                }
                let half = width / 2.0;
                let (x0, y0) = (rect.x0 + half, rect.y0 + half);
                let (w, h) = (rect.width() - width, rect.height() - width);
                if kind == b"Square" {
                    let _ = write!(out, "{x0:.3} {y0:.3} {w:.3} {h:.3} re ");
                } else {
                    let (rx, ry) = (w / 2.0, h / 2.0);
                    out += &crate::field_look::ellipse(x0 + rx, y0 + ry, rx, ry);
                }
                out += match (fill.is_some(), line.is_some()) {
                    (true, true) => "B",
                    (true, false) => "f",
                    (false, true) => "S",
                    (false, false) => return None,
                };
            }
            b"Line" => {
                let line = get("L");
                let points = self.numbers_of(&line, 4)?;
                out += &color_operator(&own.unwrap_or(vec![0.0]), true)?;
                let _ = writeln!(
                    out,
                    "{width:.3} w {:.3} {:.3} m {:.3} {:.3} l S",
                    points[0], points[1], points[2], points[3]
                );
            }
            b"Link" => {
                // Only a border that the file asks for is worth showing.
                let asked = dict.get("Border").is_some() || dict.get("BS").is_some();
                if !asked || width <= 0.0 {
                    return None;
                }
                out += &color_operator(&own.unwrap_or(vec![0.0]), true)?;
                let _ = write!(
                    out,
                    "{width:.3} w {:.3} {:.3} {:.3} {:.3} re S",
                    rect.x0 + width / 2.0,
                    rect.y0 + width / 2.0,
                    rect.width() - width,
                    rect.height() - width
                );
            }
            b"Widget" => return self.widget_look(dict, &|_| None),
            _ => return None,
        }

        let mut state = Dict::default();
        let opacity = get("CA").as_number().unwrap_or(1.0);
        state.set("ca", Object::Real(opacity));
        state.set("CA", Object::Real(opacity));
        if multiply {
            state.set("BM", Object::name("Multiply"));
        }
        let mut states = Dict::default();
        states.set("G", Object::Dict(state));
        let mut resources = Dict::default();
        resources.set("ExtGState", Object::Dict(states));
        let sides = [rect.x0, rect.y0, rect.x1, rect.y1];
        Some(form(&sides, resources, format!("/G gs\n{out}")))
    }
}

/// A form XObject with this content.
pub(crate) fn form(bounds: &[f64; 4], resources: Dict, content: String) -> Stream {
    let mut dict = Dict::default();
    dict.set("Type", Object::name("XObject"));
    dict.set("Subtype", Object::name("Form"));
    dict.set("BBox", Object::numbers(bounds));
    dict.set("Resources", Object::Dict(resources));
    Stream::new(dict, content.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        // As `date -u -d @N` gives them.
        assert_eq!(date_text(0), "D:19700101000000Z");
        assert_eq!(date_text(951_782_399), "D:20000228235959Z");
        assert_eq!(date_text(951_782_400), "D:20000229000000Z");
        assert_eq!(date_text(1_798_761_599), "D:20261231235959Z");
    }

    #[test]
    fn texts() {
        assert_eq!(text_object("a (b)"), Object::String(b"a (b)".to_vec()));
        let nepali = text_object("क्ष");
        assert_eq!(
            nepali,
            Object::String(b"\xfe\xff\x09\x15\x09\x4d\x09\x37".to_vec())
        );
        assert_eq!(text_string(nepali.as_string().unwrap()), "क्ष");
    }
}
