//! What a template is made of, as plain data. A person changes it on the
//! page for templates, an AI may write one, and [`super::make`] builds the
//! presentation from it.
//!
//! Places are left, top, width, height in pixels of a slide of 1280 x 720
//! (or of the recipe's `size`), sizes of letters in points. A color is the
//! name of one in the theme, so that everything follows the set of colors:
//! `text`, `back`, `text2`, `back2`, `accent1` to `accent6`; with `~80` 80 %
//! lighter, with `!25` 25 % darker, with `@30` 30 % opaque.
//!
//! Nothing here is required but the name. What is left out gets a usual
//! value, what makes no sense is brought into range.

use std::collections::BTreeMap;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::blocks::Block;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub name: String,
    /// What it is for and for whom, in one or two sentences.
    pub about: String,
    pub good_for: Vec<String>,
    /// How it looks, in a few words.
    pub style: String,
    /// "en" or "ne".
    pub language: String,
    /// Width and height of a slide.
    pub size: Option<[f64; 2]>,
    /// The first is the usual one; up to four.
    pub colors: Vec<ColorSet>,
    pub fonts: Fonts,
    /// What is behind a page, by its name; `*` for all.
    pub back: BTreeMap<String, Back>,
    pub look: Look,
    pub decor: Vec<Decor>,
    /// Where title, texts and pictures are, by the name of the page; `*`
    /// has the `title` and the `area` of all with content.
    pub pages: BTreeMap<String, Page>,
    /// Pages that are not wanted.
    pub without: Vec<String>,
    pub slides: Vec<Slide>,
}

/// Colors as `RRGGBB`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorSet {
    pub name: String,
    pub text: String,
    pub back: String,
    /// For what is less important.
    pub text2: String,
    /// Behind boxes, a little off `back`.
    pub back2: String,
    pub accents: Vec<String>,
    /// The accents as they were given, before they got their contrast.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fonts {
    pub head: String,
    pub body: String,
}

impl Default for Fonts {
    fn default() -> Self {
        Fonts {
            head: "Segoe UI Semibold".into(),
            body: "Segoe UI".into(),
        }
    }
}

/// One color, or two that run into each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Back {
    One(String),
    Two {
        from: String,
        to: String,
        /// 0 runs to the right, 90 down.
        #[serde(default)]
        angle: f64,
    },
}

/// How titles, boxes and lists look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Points.
    pub title: f64,
    pub text: f64,
    pub bold: bool,
    /// "left" or "center", of titles.
    pub align: String,
    /// At the title: "none", "bar", "side" or "rule".
    pub mark: String,
    pub bullet: String,
    pub accent: String,
    /// Every box of a row has a color of its own.
    pub many: bool,
    /// Boxes: "soft", "solid", "outline", "tint" or "none".
    pub fill: String,
    /// Of boxes, in pixels: 0 is square.
    pub corner: f64,
    pub line: f64,
    #[serde(deserialize_with = "yes")]
    pub shadow: bool,
    /// A line of color on top of boxes.
    pub strip: bool,
    /// Behind icons: "circle", "square", "ring" or "plain".
    pub icon: String,
    /// "path", "arrows" or "stairs".
    pub steps: String,
    pub dashed: bool,
    /// "lines", "header" or "grid".
    pub table: String,
    /// Between lines of text, 1 is single.
    pub spacing: f64,
    /// Where the number of the slide is.
    pub number: [f64; 4],
    pub frame: Frame,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            title: 32.0,
            text: 20.0,
            bold: false,
            align: "left".into(),
            mark: "none".into(),
            bullet: "•".into(),
            accent: "accent1".into(),
            many: true,
            fill: "soft".into(),
            corner: 10.0,
            line: 0.0,
            shadow: false,
            strip: false,
            icon: "circle".into(),
            steps: "path".into(),
            dashed: false,
            table: "lines".into(),
            spacing: 1.0,
            number: [1120.0, 660.0, 80.0, 28.0],
            frame: Frame::default(),
        }
    }
}

/// A picture's place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub at: Option<[f64; 4]>,
    /// Paper around it, in pixels, and more of it below.
    pub border: Option<f64>,
    pub bottom: Option<f64>,
    pub color: Option<String>,
    pub shadow: Option<bool>,
    /// Degrees.
    pub turn: Option<f64>,
    /// The color of a strip that holds it.
    pub tape: Option<String>,
    /// Which landscape shows until there is a picture, 0 to 2, and its
    /// colors: sky, far, near, sun.
    pub scene: Option<f64>,
    pub colors: BTreeMap<String, String>,
}

/// An ornament. `kind` names a building block of [`super::decor`]; what
/// else it takes is said there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decor {
    pub kind: String,
    /// Names of pages, `*` for all, `inside` for all with content.
    pub on: Vec<String>,
    pub not: Vec<String>,
    pub at: Option<[f64; 4]>,
    pub color: String,
    pub colors: Vec<String>,
    pub gradient: Option<Back>,
    pub count: Option<f64>,
    pub width: Option<f64>,
    pub size: Option<f64>,
    pub turn: Option<f64>,
    pub corner: Option<f64>,
    pub dash: String,
    pub hole: Option<f64>,
    pub strength: Option<f64>,
    pub form: String,
    pub adjust: Vec<f64>,
    pub flip: String,
    pub points: Vec<[f64; 2]>,
    pub low: Option<f64>,
    pub gap: Option<f64>,
    pub bend: Option<f64>,
    pub seed: Option<f64>,
    pub depth: Option<f64>,
    pub step: Option<f64>,
    pub small: Option<f64>,
    pub large: Option<f64>,
    pub way: String,
    pub stops: Vec<[f64; 2]>,
    pub stations: Vec<f64>,
    pub leaf: String,
    pub petals: Option<f64>,
    pub strands: Option<f64>,
    pub names: Vec<String>,
    pub places: Vec<[f64; 3]>,
    pub weight: Option<f64>,
    pub text: String,
    pub align: String,
    pub scene: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub name: Option<String>,
    pub title: Option<Place>,
    pub texts: Option<Vec<Place>>,
    pub frames: Option<Vec<Frame>>,
    /// Where cards, charts and so on go.
    pub area: Option<[f64; 4]>,
    /// Whether the slide's number shows.
    pub number: Option<bool>,
}

/// Where a title or a text is, and how it looks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub at: Option<[f64; 4]>,
    pub size: Option<f64>,
    /// "left", "center" or "right".
    pub align: Option<String>,
    /// "top", "middle" or "bottom".
    pub anchor: Option<String>,
    pub color: Option<String>,
    /// "head" for the font of titles.
    pub font: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub bullets: Option<bool>,
    /// Between lines, in percent.
    pub line: Option<f64>,
    /// Shown while it is empty.
    pub prompt: Option<String>,
}

impl Place {
    /// `self`, and from `base` what it does not say.
    pub(super) fn over(self, base: &Place) -> Place {
        fn or<T: Clone>(a: Option<T>, b: &Option<T>) -> Option<T> {
            a.or_else(|| b.clone())
        }
        Place {
            at: or(self.at, &base.at),
            size: or(self.size, &base.size),
            align: or(self.align, &base.align),
            anchor: or(self.anchor, &base.anchor),
            color: or(self.color, &base.color),
            font: or(self.font, &base.font),
            bold: or(self.bold, &base.bold),
            italic: or(self.italic, &base.italic),
            bullets: or(self.bullets, &base.bullets),
            line: or(self.line, &base.line),
            prompt: or(self.prompt, &base.prompt),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slide {
    /// "title", "section", "content", "two", "picture", "quote", "closing",
    /// or a page of this recipe.
    pub page: String,
    #[serde(deserialize_with = "words")]
    pub title: String,
    /// Lines; a tab in front lowers the level.
    #[serde(deserialize_with = "words")]
    pub text: String,
    /// For pages with several texts.
    #[serde(deserialize_with = "many_words")]
    pub texts: Vec<String>,
    /// Instead of text, or beside it.
    pub show: Option<Block>,
    /// For the speaker.
    #[serde(deserialize_with = "words")]
    pub notes: String,
}

impl Default for Slide {
    fn default() -> Self {
        Slide {
            page: "content".into(),
            title: String::new(),
            text: String::new(),
            texts: Vec::new(),
            show: None,
            notes: String::new(),
        }
    }
}

impl Recipe {
    pub fn read(json: &str) -> Result<Recipe, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn about(&self) -> super::About {
        super::About {
            name: self.name.clone(),
            description: self.about.clone(),
            good_for: self.good_for.clone(),
            language: self.language.clone(),
            look: self.style.clone(),
        }
        .tidy()
    }
}

// ---- Forgiving values: a number where text is asked for, and the like ----

fn plain(v: Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s,
        Value::Array(all) => {
            let lines: Vec<String> = all.into_iter().map(plain).collect();
            lines.join("\n")
        }
        other => other.to_string(),
    }
}

pub(super) fn words<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(plain(Value::deserialize(d)?))
}

pub(super) fn many_words<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(all) => all.into_iter().map(plain).collect(),
        Value::Null => Vec::new(),
        other => vec![plain(other)],
    })
}

pub(super) fn grid<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<String>>, D::Error> {
    let Value::Array(rows) = Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    let row = |v| match v {
        Value::Array(cells) => cells.into_iter().map(plain).collect(),
        other => vec![plain(other)],
    };
    Ok(rows.into_iter().map(row).collect())
}

fn number(v: &Value) -> f64 {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let digits = |c: &char| c.is_ascii_digit() || matches!(c, '.' | '-');
            s.chars().filter(digits).collect::<String>().parse().ok()
        }
        _ => None,
    };
    n.filter(|n: &f64| n.is_finite()).unwrap_or(0.0)
}

pub(super) fn figures<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(all) => all.iter().map(number).collect(),
        other => vec![number(&other)],
    })
}

/// `true`, or a number other than 0.
fn yes<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => b,
        Value::Null => false,
        other => number(&other) != 0.0,
    })
}
