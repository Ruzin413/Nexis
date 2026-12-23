//! What tags, attributes and styles say about text, paragraphs and cells.

use std::rc::Rc;
use std::sync::Arc;

use ed_model::doc::{
    Align, CharFormat, Color, FontRef, Highlight, LineSpacing, Link, ParaFormat, TabAlign,
    TabLeader, TabStop, Twips, Underline, VerticalAlign,
};

use crate::content::{Line, LineKind, Upright};
use crate::css::{self, color, length};
use crate::tokens::Tag;

/// The size of letters where nothing says another one, for `em`.
const PLAIN_SIZE: f32 = 12.0;

pub(crate) fn twips(points: f32) -> Twips {
    (points * 20.0).round() as Twips
}

/// What the elements inside get too.
#[derive(Clone, Debug, Default)]
pub(crate) struct Look {
    pub chars: Rc<CharFormat>,
    pub para: Rc<ParaLook>,
    /// Blanks and ends of lines count as they are.
    pub pre: bool,
    /// Blanks that Word wrote as hard ones so that they are not lost.
    pub blanks: bool,
    pub upper: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ParaLook {
    pub align: Option<Align>,
    pub spacing: Option<LineSpacing>,
    /// `mso-line-height-rule:exactly`
    pub exact: bool,
    /// Points, of all blocks around.
    pub left: f32,
    pub right: f32,
    /// Behind the paragraphs, from a block around them.
    pub paper: Option<u32>,
    pub marker: Option<String>,
    pub no_wrap: bool,
    pub upright: Option<Upright>,
}

/// What counts for one element alone.
#[derive(Clone, Debug, Default)]
pub(crate) struct Own {
    pub hidden: bool,
    /// Points: left, right, top, bottom.
    pub margin: [Option<f32>; 4],
    pub padding: [Option<f32>; 4],
    pub first: Option<f32>,
    pub sides: [Side; 4],
    pub background: Option<u32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub number_format: Option<String>,
    /// `l0 level1 lfo1`, or `Ignore`
    pub list: Option<String>,
    pub tabs: Vec<TabStop>,
    /// How many tabs a run of blanks stands for.
    pub tab_count: u32,
    pub break_before: bool,
    pub keep_next: bool,
    pub keep_lines: bool,
    /// Columns that only text runs over, not a merged cell.
    pub spills: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Side {
    kind: Option<Option<LineKind>>,
    width: Option<f32>,
    /// The width in Word, which writes at least a point for browsers.
    real: Option<f32>,
    color: Option<u32>,
}

impl Side {
    pub fn line(self) -> Option<Line> {
        let kind = self.kind??;
        let width = self.real.or(self.width).unwrap_or(2.25);
        (width > 0.0).then(|| Line {
            kind,
            width: ((width * 8.0).round() as u32).clamp(2, 96),
            color: self.color,
        })
    }

    /// Whether anything is said, also that there is none.
    pub fn is_said(&self) -> bool {
        self.kind.is_some()
    }

    pub fn solid(width: f32, color: Option<u32>) -> Side {
        Side {
            kind: Some(Some(LineKind::Solid)),
            width: Some(width),
            real: None,
            color,
        }
    }

    /// `solid windowtext 1.0pt`, in any order.
    fn read(value: &str) -> Side {
        let mut side = Side {
            kind: Some(None),
            ..Side::default()
        };
        // The blanks in `rgb(1, 2, 3)` separate nothing.
        let mut depth = 0;
        let words = value.split(|c: char| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0 && c.is_ascii_whitespace()
        });
        for word in words.filter(|w| !w.is_empty()) {
            if let Some(kind) = line_kind(word) {
                side.kind = Some(kind);
            } else if let Some(width) = line_width(word) {
                side.width = Some(width);
            } else {
                side.color = color(word).or(side.color);
            }
        }
        side
    }
}

fn line_kind(word: &str) -> Option<Option<LineKind>> {
    use LineKind::*;
    Some(Some(match word.to_ascii_lowercase().as_str() {
        "none" | "hidden" => return Some(None),
        "solid" | "groove" | "ridge" | "inset" | "outset" => Solid,
        "double" => Double,
        "dotted" => Dotted,
        "dashed" | "dash" => Dashed,
        "dot-dash" | "dot-dash-slanted" => DotDash,
        "dot-dot-dash" => DotDotDash,
        "hairline" => Hair,
        _ => return None,
    }))
}

fn line_width(word: &str) -> Option<f32> {
    match word.to_ascii_lowercase().as_str() {
        "thin" => Some(0.75),
        "medium" => Some(2.25),
        "thick" => Some(3.75),
        w => length(w, PLAIN_SIZE).filter(|w| *w >= 0.0),
    }
}

pub(crate) fn align(value: &str) -> Option<Align> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Align::Left,
        "center" | "middle" | "-webkit-center" => Align::Center,
        "right" | "end" => Align::Right,
        "justify" => Align::Justify,
        _ => return None,
    })
}

/// The highlighter nearest to a color; none for paper.
fn highlight(rgb: u32) -> Option<Highlight> {
    use Highlight::*;
    let parts = |c: u32| [c >> 16 & 255, c >> 8 & 255, c & 255].map(|c| c as i32);
    if parts(rgb).iter().all(|c| *c >= 0xF0) {
        return Option::None;
    }
    let all = [
        Black,
        Blue,
        Cyan,
        Green,
        Magenta,
        Red,
        Yellow,
        DarkBlue,
        DarkCyan,
        DarkGreen,
        DarkMagenta,
        DarkRed,
        DarkYellow,
        DarkGray,
        LightGray,
    ];
    let far = |h: &Highlight| {
        let (a, b) = (parts(h.rgb().unwrap_or(0)), parts(rgb));
        (0..3).map(|i| (a[i] - b[i]).pow(2)).sum::<i32>()
    };
    all.into_iter().min_by_key(far)
}

/// The sizes of `<font size=1>` to 7.
const SIZES: [f32; 7] = [7.5, 10.0, 12.0, 13.5, 18.0, 24.0, 36.0];

fn font_size(value: &str, around: f32) -> Option<f32> {
    let i = match value.trim().to_ascii_lowercase().as_str() {
        "xx-small" | "x-small" => 0,
        "small" => 1,
        "medium" => 2,
        "large" => 3,
        "x-large" => 4,
        "xx-large" => 5,
        "smaller" => return Some(around / 1.2),
        "larger" => return Some(around * 1.2),
        v => return length(v, around).filter(|s| (1.0..=1638.0).contains(s)),
    };
    Some(SIZES[i])
}

fn weight(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        v => v.parse::<u32>().ok().map(|w| w >= 600),
    }
}

/// `tab-stops:center 3.25in right dotted 6.5in`
fn tab_stops(value: &str) -> Vec<TabStop> {
    let (mut align, mut leader) = (TabAlign::Left, TabLeader::None);
    let mut out = Vec::new();
    for word in value.split_ascii_whitespace().take(200) {
        match word {
            "left" => align = TabAlign::Left,
            "center" => align = TabAlign::Center,
            "right" => align = TabAlign::Right,
            "decimal" => align = TabAlign::Decimal,
            "bar" => align = TabAlign::Bar,
            "dotted" => leader = TabLeader::Dot,
            "dashed" => leader = TabLeader::Hyphen,
            "lined" => leader = TabLeader::Underscore,
            // The stop of a list belongs to the list.
            "list" => return out,
            _ => {
                if let Some(pos) = length(word, PLAIN_SIZE) {
                    let pos = twips(pos);
                    out.push(TabStop { pos, align, leader });
                }
                (align, leader) = (TabAlign::Left, TabLeader::None);
            }
        }
    }
    out.sort_by_key(|t| t.pos);
    out.dedup_by_key(|t| t.pos);
    out
}

/// One to four values for left, right, top and bottom.
fn four(value: &str) -> [&str; 4] {
    let v: Vec<&str> = value.split_ascii_whitespace().collect();
    match v[..] {
        [] => [""; 4],
        [a] => [a; 4],
        [y, x] => [x, x, y, y],
        [t, x, b] => [x, x, t, b],
        [t, r, b, l, ..] => [l, r, t, b],
    }
}

fn side_of(name: &str) -> Option<usize> {
    ["left", "right", "top", "bottom"]
        .iter()
        .position(|s| *s == name)
}

impl Look {
    pub fn size(&self) -> f32 {
        self.chars.size.map_or(PLAIN_SIZE, |s| s as f32 / 2.0)
    }

    pub fn chars(&mut self) -> &mut CharFormat {
        Rc::make_mut(&mut self.chars)
    }

    pub fn para(&mut self) -> &mut ParaLook {
        Rc::make_mut(&mut self.para)
    }

    fn set_size(&mut self, points: f32) {
        let half = Some((points * 2.0).round() as u32);
        let c = self.chars();
        (c.size, c.size_cs) = (half, half);
    }

    fn set_bold(&mut self, on: bool) {
        let c = self.chars();
        (c.bold, c.bold_cs) = (Some(on), Some(on));
    }

    fn set_italic(&mut self, on: bool) {
        let c = self.chars();
        (c.italic, c.italic_cs) = (Some(on), Some(on));
    }

    fn set_font(&mut self, name: String) {
        let name = Some(FontRef::Name(name));
        let c = self.chars();
        (c.font, c.font_cs) = (name.clone(), name);
    }

    /// What the name of a tag says.
    pub fn tag(&mut self, tag: &Tag<'_>) {
        match tag.name.as_str() {
            "b" | "strong" | "th" => self.set_bold(true),
            "i" | "em" | "cite" | "dfn" | "var" | "address" => self.set_italic(true),
            "u" | "ins" => self.chars().underline = Some(Underline::Single),
            "s" | "strike" | "del" => self.chars().strike = Some(true),
            "sup" => self.chars().vertical = Some(VerticalAlign::Superscript),
            "sub" => self.chars().vertical = Some(VerticalAlign::Subscript),
            "code" | "kbd" | "samp" | "tt" | "pre" | "listing" => {
                self.set_font("Courier New".into());
                self.pre |= matches!(tag.name.as_str(), "pre" | "listing");
            }
            "small" => self.set_size(self.size() / 1.2),
            "big" => self.set_size(self.size() * 1.2),
            "mark" => self.chars().highlight = Some(Highlight::Yellow),
            "center" => self.para().align = Some(Align::Center),
            "font" => {
                if let Some(name) = tag.attr("face").and_then(css::font) {
                    self.set_font(name);
                }
                let size = tag.attr("size").and_then(|s| {
                    let n: i32 = s.trim().trim_start_matches('+').parse().ok()?;
                    let relative = s.trim().starts_with(['+', '-']);
                    let n = if relative { n.saturating_add(3) } else { n };
                    Some(SIZES[n.clamp(1, 7) as usize - 1])
                });
                if let Some(size) = size {
                    self.set_size(size);
                }
                if let Some(c) = tag.attr("color").and_then(color) {
                    self.chars().color = Some(Color::Rgb(c));
                }
            }
            "a" => {
                if let Some(url) = tag.attr("href").and_then(safe_link) {
                    let tooltip = tag.attr("title").filter(|t| !t.is_empty());
                    self.chars().link = Some(Link {
                        url: Some(url),
                        anchor: None,
                        tooltip: tooltip.map(Into::into),
                    });
                }
            }
            _ => {}
        }
        if let Some(a) = tag.attr("align").and_then(align)
            && !matches!(tag.name.as_str(), "table" | "img")
        {
            self.para().align = Some(a);
        }
        if let Some(v) = tag.attr("valign").and_then(upright) {
            self.para().upright = Some(v);
        }
    }

    /// One declaration. `around` is the size of the letters outside.
    pub fn set(&mut self, own: &mut Own, name: &str, value: &str, around: f32, cell: bool) {
        let em = self.size();
        let points = |v: &str| length(v, em).filter(|_| !v.contains('%'));
        match name {
            "font-size" => {
                if let Some(s) = font_size(value, around) {
                    self.set_size(s);
                }
            }
            "font-weight" => {
                if let Some(on) = weight(value) {
                    self.set_bold(on);
                }
            }
            "font-style" => self.set_italic(!value.eq_ignore_ascii_case("normal")),
            "font-family" => {
                if let Some(name) = css::font(value) {
                    self.set_font(name);
                }
            }
            "mso-ascii-font-family" => {
                if let Some(name) = css::font(value) {
                    self.chars().font = Some(FontRef::Name(name));
                }
            }
            "mso-bidi-font-family" => {
                if let Some(name) = css::font(value) {
                    self.chars().font_cs = Some(FontRef::Name(name));
                }
            }
            "mso-bidi-font-size" => {
                if let Some(s) = font_size(value, around) {
                    self.chars().size_cs = Some((s * 2.0).round() as u32);
                }
            }
            "mso-ansi-font-size" => {
                if let Some(s) = font_size(value, around) {
                    self.chars().size = Some((s * 2.0).round() as u32);
                }
            }
            "mso-bidi-font-weight" => self.chars().bold_cs = weight(value),
            "mso-bidi-font-style" => {
                self.chars().italic_cs = Some(!value.eq_ignore_ascii_case("normal"));
            }
            "font" => {
                // `italic bold 12px/30px Georgia, serif`
                let mut rest = value;
                while let Some((word, more)) = rest.trim().split_once(' ') {
                    let size = word.split('/').next().and_then(|s| font_size(s, around));
                    if let Some(size) = size {
                        self.set_size(size);
                        self.set(own, "font-family", more, around, cell);
                        break;
                    }
                    match weight(word) {
                        Some(true) => self.set_bold(true),
                        _ if word == "italic" => self.set_italic(true),
                        _ => {}
                    }
                    rest = more;
                }
            }
            "color" => {
                self.chars().color = match value.trim().eq_ignore_ascii_case("windowtext") {
                    true => Some(Color::Auto),
                    false => color(value).map(Color::Rgb).or(self.chars.color.clone()),
                }
            }
            "text-decoration" | "text-decoration-line" | "text-underline" => {
                let v = value.to_ascii_lowercase();
                let c = self.chars();
                if v.starts_with("none") {
                    (c.underline, c.strike) = (Some(Underline::None), Some(false));
                }
                if v.contains("line-through") {
                    c.strike = Some(true);
                }
                let kind = if name == "text-underline" { &v } else { "" };
                let lines = [
                    ("double", Underline::Double),
                    ("thick", Underline::Thick),
                    ("dotted", Underline::Dotted),
                    ("dash", Underline::Dash),
                    ("wave", Underline::Wave),
                    ("words", Underline::Words),
                    ("single", Underline::Single),
                ];
                let found = lines.into_iter().find(|(n, _)| kind.contains(n));
                if let Some((_, line)) = found {
                    c.underline = Some(line);
                } else if v.contains("underline") && c.underline.is_none() {
                    c.underline = Some(Underline::Single);
                } else if v.contains("underline") && c.underline == Some(Underline::None) {
                    c.underline = Some(Underline::Single);
                }
            }
            "vertical-align" if cell => {
                if let Some(v) = upright(value) {
                    self.para().upright = Some(v);
                }
            }
            "vertical-align" => {
                self.chars().vertical = match value {
                    "super" => Some(VerticalAlign::Superscript),
                    "sub" => Some(VerticalAlign::Subscript),
                    "baseline" => None,
                    _ => self.chars.vertical,
                }
            }
            "mso-text-raise" => {
                self.chars().raise = points(value).map(|p| (p * 2.0).round() as i32);
            }
            "letter-spacing" => {
                let space = points(value).map(|p| (p * 100.0).round() as i32);
                self.chars().spacing = space.filter(|s| *s != 0);
            }
            "text-transform" => self.upper = value.eq_ignore_ascii_case("uppercase"),
            "white-space" => {
                let v = value.to_ascii_lowercase();
                self.pre = matches!(v.as_str(), "pre" | "pre-wrap" | "break-spaces");
                self.para().no_wrap = v == "nowrap";
            }
            "mso-spacerun" => self.blanks = true,
            "text-align" => {
                if let Some(a) = align(value) {
                    self.para().align = Some(a);
                }
            }
            "line-height" => {
                let v = value.trim();
                let part =
                    |n: f32| (n > 0.0).then(|| LineSpacing::Auto((n * 240.0).round() as u32));
                let spacing = if v == "normal" {
                    part(1.0)
                } else if let Some(p) = v.strip_suffix('%') {
                    p.parse::<f32>().ok().and_then(|p| part(p / 100.0))
                } else if let Ok(n) = v.parse::<f32>() {
                    part(n)
                } else {
                    let p = length(v, em).filter(|p| *p > 0.0);
                    p.map(|p| match self.para.exact {
                        true => LineSpacing::Exact(twips(p)),
                        false => LineSpacing::AtLeast(twips(p)),
                    })
                };
                if let Some(s) =
                    spacing.filter(|s| !matches!(s, LineSpacing::Auto(n) if *n > 31680))
                {
                    self.para().spacing = Some(s);
                }
            }
            "mso-line-height-rule" => {
                let exact = value == "exactly";
                let p = self.para();
                p.exact = exact;
                if let Some(LineSpacing::AtLeast(t)) = p.spacing
                    && exact
                {
                    p.spacing = Some(LineSpacing::Exact(t));
                }
            }
            "list-style-type" | "list-style" => self.para().marker = Some(value.into()),
            "text-indent" => own.first = points(value),
            "display" => own.hidden |= value.eq_ignore_ascii_case("none"),
            "mso-hide" => own.hidden |= value == "all",
            "mso-element" => {
                own.hidden |= matches!(value, "comment-list" | "header" | "footer" | "field-begin");
            }
            "background" | "background-color" => {
                if value.trim().starts_with("transparent") {
                    own.background = None;
                } else {
                    own.background = color(value).or(own.background);
                }
            }
            "mso-highlight" => {
                self.chars().highlight = color(value).and_then(highlight);
            }
            "width" => own.width = points(value),
            "height" => own.height = points(value),
            "mso-number-format" => {
                own.number_format = Some(css::unquoted(value)).filter(|f| f.len() <= 255);
            }
            "mso-list" => own.list = Some(value.into()),
            "tab-stops" => own.tabs = tab_stops(value),
            "mso-tab-count" => own.tab_count = value.parse().unwrap_or(1).min(50),
            "page-break-before" | "break-before" => {
                own.break_before = matches!(value, "always" | "page");
            }
            "page-break-after" => own.keep_next = value == "avoid",
            "page-break-inside" => own.keep_lines = value == "avoid",
            "mso-ignore" => own.spills = value.contains("colspan"),
            "margin" | "padding" => {
                let to = if name == "margin" {
                    &mut own.margin
                } else {
                    &mut own.padding
                };
                *to = four(value).map(points);
            }
            "border" => own.sides = [Side::read(value); 4],
            "mso-border-alt" => {
                let real = Side::read(value).width;
                own.sides.iter_mut().for_each(|s| s.real = real);
            }
            "mso-color-alt" if value == "windowtext" => {
                self.chars().color = Some(Color::Auto);
            }
            "border-style" | "border-width" | "border-color" => {
                for (side, v) in own.sides.iter_mut().zip(four(value)) {
                    side.part(&name[7..], v);
                }
            }
            _ => {
                let Some((head, tail)) = name.split_once('-') else {
                    return;
                };
                // `mso-border-left-alt`
                if let Some(at) = tail
                    .strip_prefix("border-")
                    .and_then(|t| t.strip_suffix("-alt"))
                {
                    if let Some(i) = side_of(at).filter(|_| head == "mso") {
                        own.sides[i].real = Side::read(value).width;
                    }
                    return;
                }
                let (at, part) = tail.split_once('-').unwrap_or((tail, ""));
                let Some(i) = side_of(at) else { return };
                match (head, part) {
                    ("margin", "") => own.margin[i] = points(value),
                    ("padding", "") => own.padding[i] = points(value),
                    ("border", "") => {
                        let real = own.sides[i].real;
                        own.sides[i] = Side {
                            real,
                            ..Side::read(value)
                        };
                    }
                    ("border", part) => own.sides[i].part(part, value),
                    _ => {}
                }
            }
        }
    }

    /// A background behind letters is a highlighter.
    pub fn mark(&mut self, rgb: u32) {
        if let Some(h) = highlight(rgb) {
            self.chars().highlight = Some(h);
        }
    }
}

impl Side {
    fn part(&mut self, part: &str, value: &str) {
        match part {
            "style" => self.kind = line_kind(value).or(self.kind),
            "width" => self.width = line_width(value).or(self.width),
            "color" => self.color = color(value).or(self.color),
            _ => {}
        }
    }
}

fn upright(value: &str) -> Option<Upright> {
    match value.trim().to_ascii_lowercase().as_str() {
        "top" => Some(Upright::Top),
        "middle" | "center" => Some(Upright::Middle),
        "bottom" => Some(Upright::Bottom),
        _ => None,
    }
}

/// Links that open a page or a letter. No scripts, files or places in the
/// page that the text came from.
pub(crate) fn safe_link(href: &str) -> Option<String> {
    let url = href.trim();
    let scheme = url.split_once(':')?.0.to_ascii_lowercase();
    let known = ["http", "https", "mailto", "tel", "ftp"].contains(&scheme.as_str());
    let clean = !url.chars().any(char::is_control) && url.len() <= 2083;
    (known && clean).then(|| url.to_string())
}

impl Own {
    /// The format of a paragraph with this and the look around it.
    pub fn para_format(&self, look: &Look, indents: bool) -> ParaFormat {
        let p = &look.para;
        let some = |v: f32| Some(twips(v)).filter(|t| *t != 0);
        ParaFormat {
            align: p.align.clone(),
            space_before: self.margin[2].map(|m| twips(m).clamp(0, 31680)),
            space_after: self.margin[3].map(|m| twips(m).clamp(0, 31680)),
            line_spacing: p.spacing.clone(),
            indent_left: some(p.left).filter(|_| indents),
            indent_right: some(p.right).filter(|_| indents),
            indent_first: self.first.and_then(some).filter(|_| indents),
            tabs: (!self.tabs.is_empty()).then(|| Arc::from(self.tabs.clone())),
            keep_next: self.keep_next.then_some(true),
            keep_lines: self.keep_lines.then_some(true),
            page_break_before: self.break_before.then_some(true),
            shading: self
                .background
                .or(p.paper)
                .filter(|c| *c != 0xFFFFFF)
                .map(Color::Rgb),
            ..ParaFormat::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(all: &str) -> (Look, Own) {
        let (mut look, mut own) = (Look::default(), Own::default());
        for (name, value) in css::declarations(all) {
            look.set(&mut own, &name, value, 12.0, false);
        }
        (look, own)
    }

    #[test]
    fn letters_have_the_look_that_word_writes() {
        let (l, _) = set(
            "font-size:14.0pt;mso-bidi-font-size:11.0pt;font-family:\"Georgia\",serif;color:#C00000;text-underline:double;text-decoration:underline",
        );
        let c = &l.chars;
        assert_eq!((c.size, c.size_cs), (Some(28), Some(22)));
        assert_eq!(c.font, Some(FontRef::Name("Georgia".into())));
        assert_eq!(c.color, Some(Color::Rgb(0xC00000)));
        assert_eq!(c.underline, Some(Underline::Double));
        assert_eq!(
            set("font:italic bold 20px/30px Arial, serif").0.chars.size,
            Some(30)
        );
        assert_eq!(
            set("text-decoration:underline line-through").0.chars.strike,
            Some(true)
        );
    }

    #[test]
    fn borders_can_be_told_in_any_order() {
        let line = Line {
            kind: LineKind::Solid,
            width: 8,
            color: Some(0x010203),
        };
        for text in [
            "border:solid rgb(1, 2, 3) 1.0pt",
            "border:1pt #010203 solid",
            "border-width:1pt;border-style:solid;border-color:#010203",
        ] {
            let own = set(text).1;
            assert_eq!(own.sides.map(Side::line), [Some(line); 4], "{text}");
        }
        let own = set("border:solid windowtext 1.0pt;border-left:none").1;
        assert_eq!(own.sides[0].line(), None);
        assert_eq!(own.sides[1].line().unwrap().color, None);
    }

    #[test]
    fn only_harmless_links_stay() {
        assert_eq!(
            safe_link(" https://a.example/x ").as_deref(),
            Some("https://a.example/x")
        );
        for bad in [
            "javascript:alert(1)",
            "file:///C:/x.exe",
            "#top",
            "x.html",
            "data:text/html,x",
        ] {
            assert_eq!(safe_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_marker_has_the_nearest_color() {
        assert_eq!(highlight(0xFFFF00), Some(Highlight::Yellow));
        assert_eq!(highlight(0xFFF200), Some(Highlight::Yellow));
        assert_eq!(highlight(0xFFFFFF), None);
        assert_eq!(highlight(0xC8C8C8), Some(Highlight::LightGray));
    }
}
