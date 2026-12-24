//! A presentation from a recipe: theme, master, layouts and sample slides.

use std::fmt::Write;

use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::Presentation;
use ed_pptx::PptxFile;

use super::colors::{Set, Spec, c, clean, number};
use super::decor::{self, scenery};
use super::draw::{
    Align, Anchor, Box4, CHART, Draw, Fill, Line, Paint, Run, Style, emu, escape, runs_xml,
};
use super::measure::{self, tall};
use super::package::Parts;
use super::recipe::{Frame, Page, Place, Recipe, Slide};
use super::{Logo, TemplateError};

const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT: &str = "application/vnd.openxmlformats-officedocument.";
const SLOTS: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];
/// The usual pages, in their order, with their names and what they are in
/// the file.
const PAGES: [(&str, &str, &str); 9] = [
    ("title", "Title Slide", "title"),
    ("content", "Title and Content", "obj"),
    ("section", "Section", "secHead"),
    ("two", "Two Contents", "twoObj"),
    ("picture", "Picture with Text", "picTx"),
    ("quote", "Quote", ""),
    ("only", "Title Only", "titleOnly"),
    ("closing", "Closing", ""),
    ("blank", "Blank", "blank"),
];
/// Of the texts of a layout.
const INDEX: [u32; 12] = [1, 2, 13, 14, 15, 16, 17, 18, 19, 20, 31, 32];
const PICTURES: u32 = 21;
const MOST_FRAMES: usize = 9;
/// Of one presentation.
const MOST_SLIDES: usize = 60;
const MOST_PAGES: usize = 30;
const MOST_DECOR: usize = 80;

struct Prompts {
    title: &'static str,
    subtitle: &'static str,
    text: &'static str,
    picture: &'static str,
    levels: [&'static str; 5],
}

const ENGLISH: Prompts = Prompts {
    title: "Click to add a title",
    subtitle: "Click to add a subtitle",
    text: "Click to add text",
    picture: "Click the icon to add a picture",
    levels: [
        "Click to add text",
        "Second level",
        "Third level",
        "Fourth level",
        "Fifth level",
    ],
};
const NEPALI: Prompts = Prompts {
    title: "शीर्षक लेख्नुहोस्",
    subtitle: "उपशीर्षक लेख्नुहोस्",
    text: "यहाँ लेख्नुहोस्",
    picture: "तस्बिर राख्नुहोस्",
    levels: ["यहाँ लेख्नुहोस्", "दोस्रो तह", "तेस्रो तह", "चौथो तह", "पाँचौँ तह"],
};

fn place(at: [f64; 4], size: f64, anchor: &str) -> Place {
    Place {
        at: Some(at),
        size: Some(size),
        anchor: Some(anchor.into()),
        ..Place::default()
    }
}

/// What a page has, unless the recipe says otherwise.
fn usual(name: &str) -> Page {
    let body = |x, w| Place {
        at: Some([x, 170.0, w, 460.0]),
        ..Place::default()
    };
    match name {
        "title" => Page {
            title: Some(place([90.0, 210.0, 760.0, 170.0], 54.0, "bottom")),
            texts: Some(vec![place([90.0, 396.0, 760.0, 90.0], 22.0, "top")]),
            ..Page::default()
        },
        "content" => Page {
            title: Some(Place::default()),
            texts: Some(vec![body(80.0, 1120.0)]),
            ..Page::default()
        },
        "section" => Page {
            title: Some(place([90.0, 270.0, 800.0, 150.0], 46.0, "bottom")),
            texts: Some(vec![place([90.0, 434.0, 800.0, 80.0], 20.0, "top")]),
            ..Page::default()
        },
        "two" => Page {
            title: Some(Place::default()),
            texts: Some(vec![body(80.0, 540.0), body(660.0, 540.0)]),
            ..Page::default()
        },
        "picture" => Page {
            title: Some(place([700.0, 130.0, 500.0, 110.0], 32.0, "bottom")),
            texts: Some(vec![place([700.0, 256.0, 500.0, 370.0], 18.0, "top")]),
            frames: Some(vec![Frame {
                at: Some([0.0, 0.0, 620.0, 720.0]),
                ..Frame::default()
            }]),
            ..Page::default()
        },
        "quote" => {
            let center = |p: Place| Place {
                align: Some("center".into()),
                ..p
            };
            Page {
                title: Some(Place {
                    line: Some(100.0),
                    ..center(place([170.0, 170.0, 940.0, 250.0], 42.0, "bottom"))
                }),
                texts: Some(vec![Place {
                    color: Some("text2".into()),
                    ..center(place([170.0, 440.0, 940.0, 50.0], 20.0, "top"))
                }]),
                ..Page::default()
            }
        }
        "closing" => Page {
            title: Some(place([90.0, 230.0, 760.0, 140.0], 50.0, "bottom")),
            texts: Some(vec![place([90.0, 390.0, 760.0, 130.0], 20.0, "top")]),
            ..Page::default()
        },
        _ => Page {
            title: Some(Place::default()),
            ..Page::default()
        },
    }
}

/// A place with everything known.
#[derive(Clone, Debug)]
struct Spot {
    at: Box4,
    size: f64,
    align: Align,
    anchor: Anchor,
    color: Spec,
    head: bool,
    bold: Option<bool>,
    italic: Option<bool>,
    bullets: bool,
    line: Option<f64>,
    prompt: String,
    /// Takes content of any kind.
    any: bool,
}

struct Layout<'s> {
    key: String,
    name: String,
    kind: &'static str,
    back: Option<Fill>,
    draw: Draw<'s>,
    title: Option<Spot>,
    texts: Vec<Spot>,
    frames: usize,
    area: Box4,
    number: bool,
}

/// What a placeholder in a layout says besides its place.
#[derive(Default)]
struct Said<'a> {
    align: Option<Align>,
    anchor: Option<Anchor>,
    color: Option<Spec>,
    sizes: Vec<f64>,
    bold: Option<bool>,
    italic: Option<bool>,
    head: bool,
    line: Option<f64>,
    plain: bool,
    pad: Option<[f64; 4]>,
    turn: f64,
    prompt: Option<&'a str>,
}

/// Everything a recipe leaves open is decided here.
pub(super) fn style_of(r: &Recipe) -> (Style, Vec<String>) {
    let mut look = r.look.clone();
    let sane = |v: f64, usual: f64, least: f64, most: f64| {
        (if v.is_finite() { v } else { usual }).clamp(least, most)
    };
    look.title = sane(look.title, 32.0, 20.0, 54.0);
    look.text = sane(look.text, 20.0, 14.0, 28.0);
    look.corner = sane(look.corner, 10.0, 0.0, 40.0);
    look.line = sane(look.line, 0.0, 0.0, 6.0);
    look.spacing = sane(look.spacing, 1.0, 0.8, 1.6);
    if !look.accent.starts_with("accent") || Spec::parse(&look.accent).is_none() {
        look.accent = "accent1".into();
    }
    if look.bullet.is_empty() || look.bullet.chars().count() > 2 {
        look.bullet = "•".into();
    }
    let size = r.size.unwrap_or([1280.0, 720.0]);
    // From 1 to 56 inches, as PowerPoint allows; letters need more.
    let size = size.map(|v| sane(v, 1000.0, 400.0, 5376.0));
    look.number = tidy(look.number, (size[0], size[1]));
    let sets = clean(&r.colors);
    let face = |name: &str, usual: &str| match name.trim() {
        "" => usual.to_owned(),
        name => name.chars().take(60).collect(),
    };
    let nepali = r.language.starts_with("ne");
    let usual = if nepali { "Nirmala UI" } else { "Segoe UI" };
    let style = Style {
        sets: sets.iter().map(|s| s.1).collect(),
        look,
        head: face(&r.fonts.head, usual),
        body: face(&r.fonts.body, usual),
        lang: if nepali { "ne-NP" } else { "en-US" },
        size: (size[0], size[1]),
    };
    (style, sets.into_iter().map(|s| s.0).collect())
}

/// A place on the slide.
fn tidy(at: [f64; 4], (w, h): (f64, f64)) -> [f64; 4] {
    let [x, y, a, b] = at.map(|v| if v.is_finite() { v } else { 0.0 });
    let (a, b) = (a.clamp(24.0, w), b.clamp(16.0, h));
    [x.clamp(0.0, w - a), y.clamp(0.0, h - b), a, b]
}

pub(super) struct Built {
    pub bytes: Vec<u8>,
    /// What was made smaller or left out, with the number of the slide.
    pub notes: Vec<String>,
    speaker: Vec<String>,
}

pub(super) struct Builder<'s> {
    recipe: &'s Recipe,
    style: &'s Style,
    prompts: &'static Prompts,
    layouts: Vec<Layout<'s>>,
}

impl<'s> Builder<'s> {
    /// Lays out all pages of the recipe, or only the one with this name.
    pub fn new(recipe: &'s Recipe, style: &'s Style, only: Option<&str>) -> Builder<'s> {
        let mut b = Builder {
            recipe,
            style,
            prompts: if style.is_nepali() { &NEPALI } else { &ENGLISH },
            layouts: Vec::new(),
        };
        // Content and text are what everything else falls back to.
        let needed = ["title", "content", "two", "only"];
        let wanted = |n: &&str| needed.contains(n) || !recipe.without.iter().any(|w| w == n);
        let own = recipe.pages.keys().map(String::as_str);
        let own = own.filter(|n| *n != "*" && !PAGES.iter().any(|p| p.0 == *n));
        let names: Vec<&str> = PAGES
            .iter()
            .map(|p| p.0)
            .filter(wanted)
            .chain(own)
            .filter(|n| only.is_none_or(|o| o == *n))
            .take(MOST_PAGES)
            .collect();
        for name in names {
            let l = b.lay_out(name);
            b.layouts.push(l);
        }
        b
    }

    /// The first page, for a slide that somebody else fills.
    pub fn page(&self) -> Option<(&Draw<'s>, Box4)> {
        self.layouts.first().map(|l| (&l.draw, l.area))
    }

    fn back(&self, name: &str) -> Option<Fill> {
        self.recipe.back.get(name).map(decor::fill)
    }

    /// In the units of the usual slide, for one of another size.
    fn scaled(&self, at: [f64; 4]) -> [f64; 4] {
        let (x, y) = (self.style.size.0 / 1280.0, self.style.size.1 / 720.0);
        [at[0] * x, at[1] * y, at[2] * x, at[3] * y]
    }

    fn spot(&self, p: Place, usual_at: [f64; 4], usual: &Place, size: f64) -> Spot {
        // What the recipe says is meant for its own size of slides.
        let at = match p.at {
            Some(at) => at,
            None => self.scaled(usual.at.unwrap_or(usual_at)),
        };
        let p = p.over(usual);
        let wide = self.style.size.0;
        let size = p.size.filter(|s| s.is_finite()).unwrap_or(size);
        let [x, y, w, h] = tidy(at, self.style.size);
        Spot {
            at: (x, y, w, h),
            size: size.clamp(10.0, (wide / 10.0).min(120.0)),
            align: Align::of(p.align.as_deref().unwrap_or("left")),
            anchor: Anchor::of(p.anchor.as_deref().unwrap_or("top")),
            color: c(p.color.as_deref().unwrap_or("text")),
            head: p.font.as_deref() == Some("head"),
            bold: p.bold,
            italic: p.italic,
            bullets: p.bullets.unwrap_or(false),
            line: p
                .line
                .filter(|l| l.is_finite())
                .map(|l| l.clamp(70.0, 200.0)),
            prompt: p.prompt.unwrap_or_default(),
            any: false,
        }
    }

    fn lay_out(&self, name: &str) -> Layout<'s> {
        let style = self.style;
        let look = &style.look;
        let empty = Page::default();
        let mine = self.recipe.pages.get(name).unwrap_or(&empty);
        let all = self.recipe.pages.get("*").unwrap_or(&empty);
        let usual = usual(name);
        let known = PAGES.iter().find(|p| p.0 == name);
        let inner = matches!(name, "content" | "two" | "only");
        let page = self.back(name);
        let below = page.clone().or_else(|| self.back("*"));
        let mut d = Draw::new(style, below.unwrap_or(Fill::One(c("back"))));
        self.decorate(&mut d, name);

        // Pictures.
        let frames = mine.frames.as_ref().or(usual.frames.as_ref());
        let frames = frames.map_or(&[][..], Vec::as_slice);
        let frames = &frames[..frames.len().min(MOST_FRAMES)];
        let own = mine.frames.is_some();
        for (i, f) in frames.iter().enumerate() {
            self.frame(&mut d, f, i, own);
        }

        // The title.
        let title = (name != "blank").then(|| {
            let head = Place {
                align: Some(look.align.clone()),
                anchor: Some("middle".into()),
                size: Some(look.title),
                ..Place::default()
            };
            let common = all.title.clone().filter(|_| inner || known.is_none());
            let own_at = common.as_ref().and_then(|t| t.at);
            let base = match common {
                Some(t) => t.over(&head),
                None => head,
            };
            let given = usual.title.clone().unwrap_or_default();
            // Places of the recipe go before the usual ones.
            let usual_at = [80.0, 56.0, 1120.0, 90.0];
            let mut p = mine.title.clone().unwrap_or_default();
            if p.at.is_none() && given.at.is_none() {
                p.at = own_at;
            }
            self.spot(p, usual_at, &given.over(&base), look.title)
        });
        if let Some(t) = &title {
            if inner {
                self.mark(&mut d, t);
            }
            let bold = t.bold == Some(true);
            let ink = d.sure_ink(t.color, t.at, t.size, bold);
            let said = Said {
                align: (t.align != Align::of(&look.align)).then_some(t.align),
                anchor: Some(t.anchor),
                color: (ink != c("text")).then_some(ink),
                sizes: if t.size == look.title {
                    vec![]
                } else {
                    vec![t.size]
                },
                bold: t.bold,
                italic: t.italic,
                line: t.line,
                pad: Some([0.0, 5.0, 0.0, 5.0]),
                prompt: Some(&t.prompt)
                    .filter(|p| !p.is_empty())
                    .map(String::as_str),
                ..Said::default()
            };
            let kind = if name == "title" { "ctrTitle" } else { "title" };
            self.placeholder(&mut d, kind, 0, t.at, said);
        }

        // Texts.
        let area = mine.area.or(all.area).map(|a| tidy(a, style.size));
        let area = area.unwrap_or_else(|| self.scaled([80.0, 170.0, 1120.0, 460.0]));
        let given = usual.texts.unwrap_or_default();
        let count = mine.texts.as_ref().map_or(given.len(), Vec::len);
        let mut texts = Vec::new();
        for i in 0..count.min(INDEX.len()) {
            let mut p = mine
                .texts
                .as_ref()
                .map_or_else(Place::default, |t| t[i].clone());
            let base = given.get(i).cloned().unwrap_or_default();
            if inner && p.at.is_none() && all.area.is_some() {
                let n = given.len().max(1) as f64;
                let w = (area[2] + 40.0) / n - 40.0;
                p.at = Some([area[0] + i as f64 * (w + 40.0), area[1], w, area[3]]);
            }
            let mut t = self.spot(p, [80.0, 170.0, 1120.0, 460.0], &base, look.text);
            t.any = inner;
            let bold = t.bold == Some(true);
            let ink = d.sure_ink(t.color, t.at, t.size, bold);
            let same = t.any && (t.size - look.text).abs() < 0.1;
            let said = Said {
                align: (t.align != Align::Left).then_some(t.align),
                anchor: Some(t.anchor),
                color: (ink != c("text")).then_some(ink),
                sizes: match same {
                    true => vec![],
                    false => self.sizes().map(|s| s * t.size / look.text).to_vec(),
                },
                bold: t.bold,
                italic: t.italic,
                head: t.head,
                line: t.line,
                plain: !t.any && !t.bullets,
                pad: Some([0.0, 5.0, 0.0, 5.0]),
                prompt: Some(&t.prompt)
                    .filter(|p| !p.is_empty())
                    .map(String::as_str),
                ..Said::default()
            };
            let kind = match (name, i) {
                ("title", 0) => "subTitle",
                _ if t.any => "obj",
                _ => "body",
            };
            self.placeholder(&mut d, kind, INDEX[i], t.at, said);
            texts.push(t);
        }
        let number = mine
            .number
            .or(all.number)
            .unwrap_or(!matches!(name, "title" | "closing" | "section"));
        if number {
            self.small(&mut d, false);
        }
        Layout {
            key: name.into(),
            name: match (&mine.name, known) {
                (Some(n), _) => n.clone(),
                (None, Some(p)) => p.1.into(),
                (None, None) => name.into(),
            },
            kind: known.map_or("", |p| p.2),
            back: page,
            draw: d,
            title,
            texts,
            frames: frames.len(),
            area: (area[0], area[1], area[2], area[3]),
            number,
        }
    }

    fn decorate(&self, d: &mut Draw, name: &str) {
        let inner = !matches!(name, "title" | "section" | "closing" | "quote");
        for item in self.recipe.decor.iter().take(MOST_DECOR) {
            let has = |all: &[String], n: &str| all.iter().any(|v| v == n);
            let general =
                item.on.is_empty() || has(&item.on, "*") || inner && has(&item.on, "inside");
            if has(&item.on, name) || general && !has(&item.not, name) {
                decor::draw(d, item);
            }
        }
    }

    fn frame(&self, d: &mut Draw, f: &Frame, i: usize, own: bool) {
        let look = &self.style.look.frame;
        let at = f.at.unwrap_or([80.0, 170.0, 540.0, 460.0]);
        // A picture may go up to the edge.
        let at = if own { at } else { self.scaled(at) };
        let [x, y, w, h] = tidy(at, self.style.size);
        let or = |a: Option<f64>, b: Option<f64>, most: f64| {
            let v = a.or(b).filter(|v| v.is_finite()).unwrap_or(0.0);
            v.clamp(-most, most)
        };
        let turn = or(f.turn, look.turn, 45.0);
        let border = or(f.border, look.border, 60.0).max(0.0);
        let bottom = or(f.bottom, look.bottom, 200.0).max(0.0);
        if border > 0.0 {
            let color = f.color.as_ref().or(look.color.as_ref());
            let color = color.filter(|v| *v != "white");
            let paper = c(color.map_or("back2", String::as_str));
            let p = Paint {
                turn,
                shadow: f.shadow.or(look.shadow).unwrap_or(false),
                ..Paint::fill(paper, "Frame")
            };
            let around = (
                x - border,
                y - border,
                w + 2.0 * border,
                h + 2.0 * border + bottom,
            );
            d.rect(around, 0.0, p);
        }
        // Turned about the middle of the frame, not of the picture.
        let (sin, cos) = turn.to_radians().sin_cos();
        let off = bottom / 2.0;
        let (x, y) = (x + off * sin, y + off - off * cos);
        let scene = f.scene.filter(|s| s.is_finite()).unwrap_or(i as f64);
        scenery(
            d,
            (x, y, w, h),
            scene.clamp(0.0, 90.0) as usize % 3,
            turn,
            &f.colors,
        );
        if let Some(tape) = f.tape.as_ref().or(look.tape.as_ref()) {
            let lean = if i % 2 == 1 { -4.0 } else { 3.0 };
            let p = Paint {
                turn: turn + lean,
                ..Paint::fill(c(tape), "Tape")
            };
            let at = (x + w / 2.0 - 55.0, y - border - 16.0, 110.0, 32.0);
            d.rect(at, 0.0, p);
        }
        let ink = d.ink(
            c("text"),
            (x + w * 0.2, y + 8.0, w * 0.6, 40.0),
            16.0,
            false,
        );
        let said = Said {
            sizes: vec![16.0],
            color: Some(ink),
            align: Some(Align::Center),
            plain: true,
            turn,
            ..Said::default()
        };
        self.placeholder(d, "pic", PICTURES + i as u32, (x, y, w, h), said);
    }

    fn mark(&self, d: &mut Draw, t: &Spot) {
        let (x, y, w, h) = t.at;
        let paint = Paint::fill(self.style.main(), "Mark");
        match self.style.look.mark.as_str() {
            "bar" => {
                let x = match t.align {
                    Align::Left => x,
                    Align::Center => x + w / 2.0 - 32.0,
                    Align::Right => x + w - 64.0,
                };
                d.rect((x, y + h + 2.0, 64.0, 5.0), 0.0, paint);
            }
            "side" => d.rect((x - 22.0, y + 10.0, 6.0, h - 20.0), 0.0, paint),
            "rule" => {
                let line = Line::new(c("text@30"), 1.0);
                d.line((x, y + h + 4.0), (x + w, y + h + 4.0), line);
            }
            _ => {}
        }
    }

    /// Date, footer and number.
    fn small(&self, d: &mut Draw, master: bool) {
        let (w, h) = self.style.size;
        let [x, y, a, b] = self.style.look.number;
        let (x, y) = match (w, h) == (1280.0, 720.0) {
            true => (x, y),
            false => (w - 80.0 - a, h - 56.0),
        };
        let ink = (!master).then(|| d.ink(c("text@70"), (x, y, a, b), 11.0, false));
        let said = |align| Said {
            sizes: vec![11.0],
            color: ink,
            align,
            anchor: Some(Anchor::Middle),
            pad: Some([0.0, 2.0, 0.0, 2.0]),
            ..Said::default()
        };
        let n = if master { 2 } else { 10 };
        let left = (80.0, y, 200.0, b);
        let middle = (w / 4.0, y, w / 2.0, b);
        self.placeholder(d, "dt", n, left, said(None));
        self.placeholder(d, "ftr", n + 1, middle, said(Some(Align::Center)));
        self.placeholder(d, "sldNum", n + 2, (x, y, a, b), said(Some(Align::Right)));
    }

    fn sizes(&self) -> [f64; 5] {
        let t = self.style.look.text;
        let least = 12.0f64.min(t);
        [t, t - 2.0, t - 4.0, t - 6.0, t - 6.0].map(|s: f64| s.max(least))
    }

    /// One of a master or a layout.
    fn placeholder(&self, d: &mut Draw, kind: &str, index: u32, at: Box4, s: Said) {
        let n = d.id();
        let lang = self.style.lang;
        let small = matches!(kind, "sldNum" | "dt" | "ftr");
        let (label, prompt) = match kind {
            "title" | "ctrTitle" => ("Title", self.prompts.title),
            "subTitle" => ("Subtitle", self.prompts.subtitle),
            "body" => ("Text Placeholder", self.prompts.text),
            "pic" => ("Picture Placeholder", self.prompts.picture),
            "sldNum" => ("Slide Number Placeholder", ""),
            "dt" => ("Date Placeholder", ""),
            "ftr" => ("Footer Placeholder", ""),
            _ => ("Content Placeholder", ""),
        };
        let mut attrs = match kind {
            "obj" => String::new(),
            kind => format!(r#" type="{kind}""#),
        };
        if small {
            attrs += r#" sz="quarter""#;
        }
        if index > 0 {
            let _ = write!(attrs, r#" idx="{index}""#);
        }
        if s.prompt.is_some() {
            attrs += r#" hasCustomPrompt="1""#;
        }
        let mut body = String::new();
        if let Some(a) = s.anchor {
            let _ = write!(body, r#" anchor="{}""#, a.xml());
        }
        if let Some([l, t, r, b]) = s.pad.map(|p| p.map(emu)) {
            let _ = write!(body, r#" lIns="{l}" tIns="{t}" rIns="{r}" bIns="{b}""#);
        }
        let many = matches!(kind, "body" | "obj" | "subTitle" | "pic");
        let levels = self.levels(&s, many);
        let run = |t: &str| runs_xml(t, Run::default(), c("accent1"), lang);
        let words = match kind {
            "sldNum" => field("\u{2039}#\u{203a}", lang),
            "dt" | "ftr" => format!("<a:p>{}</a:p>", run("")),
            "obj" => self.five_levels(),
            _ => format!("<a:p>{}</a:p>", run(s.prompt.unwrap_or(prompt))),
        };
        let fit = if small { "" } else { "<a:normAutofit/>" };
        let turn = match s.turn {
            0.0 => String::new(),
            t => format!(r#" rot="{}""#, (t.rem_euclid(360.0) * 60_000.0).round()),
        };
        let (x, y, w, h) = at;
        let [x, y, w, h] = [x, y, w, h].map(emu);
        d.items.push(format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="{label} {}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph{attrs}/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm{turn}><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr{body}>{fit}</a:bodyPr><a:lstStyle>{levels}</a:lstStyle>{words}</p:txBody></p:sp>"#,
            n - 1
        ));
    }

    fn five_levels(&self) -> String {
        let lang = self.style.lang;
        let all = self.prompts.levels.iter().enumerate();
        all.map(|(i, t)| {
            let runs = runs_xml(t, Run::default(), c("accent1"), lang);
            match i {
                0 => format!("<a:p>{runs}</a:p>"),
                i => format!(r#"<a:p><a:pPr lvl="{i}"/>{runs}</a:p>"#),
            }
        })
        .collect()
    }

    fn levels(&self, s: &Said, many: bool) -> String {
        let silent = s.align.is_none()
            && s.color.is_none()
            && s.sizes.is_empty()
            && s.bold.is_none()
            && s.italic.is_none()
            && s.line.is_none()
            && !(s.head || s.plain);
        if silent {
            return String::new();
        }
        let mut out = String::new();
        let count = if many { 5 } else { 1 };
        for i in 0..count {
            let mut a = String::new();
            if s.plain && many {
                let _ = write!(a, r#" marL="{}" indent="0""#, emu(18.0 * i as f64));
            }
            if let Some(v) = s.align {
                let _ = write!(a, r#" algn="{}""#, v.xml());
            }
            let mut inside = String::new();
            if let Some(v) = s.line {
                let _ = write!(
                    inside,
                    r#"<a:lnSpc><a:spcPct val="{}"/></a:lnSpc>"#,
                    (v * 1000.0).round()
                );
            }
            if s.plain && many {
                inside += "<a:buNone/>";
            }
            let mut r = String::new();
            if let Some(v) = s.sizes.get(i).or(s.sizes.last()) {
                let _ = write!(r, r#" sz="{}""#, (v * 2.0).round() * 50.0);
            }
            for (name, v) in [("b", s.bold), ("i", s.italic)] {
                if let Some(v) = v {
                    let _ = write!(r, r#" {name}="{}""#, u8::from(v));
                }
            }
            let mut look = s.color.map_or(String::new(), |v| Fill::One(v).xml());
            if s.head {
                look += r#"<a:latin typeface="+mj-lt"/><a:cs typeface="+mj-cs"/>"#;
            }
            let i = i + 1;
            let _ = write!(
                out,
                "<a:lvl{i}pPr{a}>{inside}<a:defRPr{r}>{look}</a:defRPr></a:lvl{i}pPr>"
            );
        }
        out
    }

    // ---- Slides ----

    fn slide(&self, s: &Slide, number: usize) -> (usize, Draw<'s>) {
        let find = |name: &str| self.layouts.iter().position(|l| l.key == name);
        let page = match (&s.show, s.page.as_str()) {
            (Some(_), "content" | "only" | "two" | "") => {
                let beside = !s.text.is_empty() || !s.texts.is_empty();
                if beside { "two" } else { "only" }
            }
            (None, "") => "content",
            (_, page) => page,
        };
        let at = find(page).or_else(|| find("content")).unwrap_or(0);
        let l = &self.layouts[at];
        let look = &self.style.look;
        let mut d = Draw::on(&l.draw);
        if !(s.show.is_none() || l.key == "two" || l.key == "only") {
            d.note(format!(
                "The page \u{201c}{page}\u{201d} has no room for a block."
            ));
        }
        if let Some(t) = l.title.as_ref().filter(|_| !s.title.is_empty()) {
            let set = measure::Set {
                face: &self.style.head,
                bold: look.bold || t.bold == Some(true),
                line: 0.9,
                gap: 0.0,
            };
            let size = self.fits(&mut d, &s.title, t, 18.0, set);
            let kind = if l.key == "title" {
                "ctrTitle"
            } else {
                "title"
            };
            self.write(&mut d, kind, 0, Some(&s.title), size);
        }
        let one = [s.text.clone()];
        let texts = match s.texts.is_empty() {
            false => &s.texts[..],
            true if s.text.is_empty() => &[][..],
            true => &one[..],
        };
        let taken = usize::from(s.show.is_some() && l.key == "two");
        let room = l.texts.len().saturating_sub(taken);
        if texts.len() > room {
            d.note(format!("The page has places for {room} texts only."));
        }
        for (i, text) in texts.iter().take(room).enumerate() {
            if text.is_empty() {
                continue;
            }
            let t = &l.texts[i];
            let set = measure::Set {
                face: if t.head {
                    &self.style.head
                } else {
                    &self.style.body
                },
                bold: t.bold == Some(true),
                line: look.spacing,
                gap: look.text * 0.5,
            };
            let size = self.fits(&mut d, text, t, 12.0, set);
            let kind = match (l.key.as_str(), i) {
                ("title", 0) => "subTitle",
                _ if t.any => "obj",
                _ => "body",
            };
            self.write(&mut d, kind, INDEX[i], Some(text), size);
        }
        for i in 0..l.frames {
            self.write(&mut d, "pic", PICTURES + i as u32, None, None);
        }
        match (&s.show, l.key.as_str()) {
            (Some(b), "two") => b.draw(&mut d, l.texts.get(1).map_or(l.area, |t| t.at)),
            (Some(b), "only") => b.draw(&mut d, l.area),
            _ => {}
        }
        if l.number {
            let n = d.id();
            let words = field(&number.to_string(), self.style.lang);
            d.items.push(format!(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="Slide Number Placeholder {}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldNum" sz="quarter" idx="12"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{words}</p:txBody></p:sp>"#,
                n - 1
            ));
        }
        (at, d)
    }

    /// A smaller size at which the text stays in its box, if it needs one.
    fn fits(
        &self,
        d: &mut Draw,
        text: &str,
        t: &Spot,
        least: f64,
        set: measure::Set,
    ) -> Option<f64> {
        let (_, _, w, h) = t.at;
        let mut size = t.size;
        let high = |size: f64| {
            let gap = set.gap * size / self.style.look.text;
            tall(text, w - 24.0, size, measure::Set { gap, ..set })
        };
        while size > least && high(size) > h - 10.0 {
            size -= 1.0;
        }
        if high(size) > h - 10.0 {
            let begin: String = text.chars().take(40).collect();
            d.note(format!(
                "Too much text, it does not fit: \u{201c}{begin}\u{201d}."
            ));
        }
        (size < t.size).then_some(size)
    }

    fn write(&self, d: &mut Draw, kind: &str, index: u32, text: Option<&str>, size: Option<f64>) {
        let n = d.id();
        let label = match kind {
            "title" | "ctrTitle" => "Title",
            "subTitle" => "Subtitle",
            "pic" => "Picture Placeholder",
            "body" => "Text Placeholder",
            _ => "Content Placeholder",
        };
        let mut attrs = match kind {
            "obj" => String::new(),
            kind => format!(r#" type="{kind}""#),
        };
        if index > 0 {
            let _ = write!(attrs, r#" idx="{index}""#);
        }
        let words = placeholder_text(text.unwrap_or(""), size, self.style);
        d.items.push(format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="{label} {}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph{attrs}/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{words}</p:txBody></p:sp>"#,
            n - 1
        ));
    }

    // ---- The file ----

    fn theme(&self, name: &str, set_name: &str, set: &Set) -> String {
        let colors: String = SLOTS
            .iter()
            .zip(set)
            .map(|(slot, v)| {
                let v = number(*v);
                format!(r#"<a:{slot}><a:srgbClr val="{v:06X}"/></a:{slot}>"#)
            })
            .collect();
        let font = |tag: &str, face: &str| {
            let face = escape(face);
            format!(
                r#"<a:{tag}><a:latin typeface="{face}"/><a:ea typeface=""/><a:cs typeface="Nirmala UI"/><a:font script="Deva" typeface="Nirmala UI"/></a:{tag}>"#
            )
        };
        let (major, minor) = (
            font("majorFont", &self.style.head),
            font("minorFont", &self.style.body),
        );
        const PH: &str = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
        const DOWN: &str = r#"<a:gradFill rotWithShape="1"><a:gsLst><a:gs pos="0"><a:schemeClr val="phClr"/></a:gs><a:gs pos="100000"><a:schemeClr val="phClr"><a:shade val="82000"/></a:schemeClr></a:gs></a:gsLst><a:lin ang="5400000" scaled="0"/></a:gradFill>"#;
        let lines: String = [9525, 19050, 28575]
            .map(|w| {
                format!(
                    r#"<a:ln w="{w}" cap="flat" cmpd="sng" algn="ctr">{PH}<a:prstDash val="solid"/><a:round/></a:ln>"#
                )
            })
            .concat();
        let cast = |k: f64| {
            format!(
                r#"<a:effectStyle><a:effectLst><a:outerShdw blurRad="{}" dist="{}" dir="5400000" algn="ctr" rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="20000"/></a:srgbClr></a:outerShdw></a:effectLst></a:effectStyle>"#,
                emu(16.0 * k),
                emu(4.0 * k)
            )
        };
        let (half, whole) = (cast(0.5), cast(1.0));
        let (name, set_name) = (escape(name), escape(set_name));
        format!(
            r#"{DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="{name}"><a:themeElements><a:clrScheme name="{set_name}">{colors}</a:clrScheme><a:fontScheme name="{name}">{major}{minor}</a:fontScheme><a:fmtScheme name="{name}"><a:fillStyleLst>{PH}{PH}{DOWN}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle>{half}{whole}</a:effectStyleLst><a:bgFillStyleLst>{PH}{PH}{DOWN}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
        )
    }

    /// The styles of text of the master, and those of other shapes.
    fn styles(&self) -> (String, String) {
        let look = &self.style.look;
        let run = |size: f64, face: &str, bold: bool| {
            let b = if bold { r#" b="1""# } else { "" };
            format!(
                r#"<a:defRPr sz="{}"{b} kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+{face}-lt"/><a:ea typeface="+{face}-ea"/><a:cs typeface="+{face}-cs"/></a:defRPr>"#,
                (size * 2.0).round() * 50.0
            )
        };
        const REST: &str =
            r#"defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1""#;
        let title = format!(
            r#"<p:titleStyle><a:lvl1pPr algn="{}" {REST}><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:buNone/>{}</a:lvl1pPr></p:titleStyle>"#,
            Align::of(&look.align).xml(),
            run(look.title, "mj", look.bold)
        );
        let sizes = self.sizes();
        let bullet = escape(&look.bullet);
        let accent = self.style.bullets().xml();
        let spacing = (look.spacing * 100_000.0).round();
        let (mut body, mut other, mut left) = (String::new(), String::new(), 0.0);
        for i in 0..9 {
            let size = sizes[i.min(4)];
            let hang = size * 1.25;
            left += hang;
            let before = look.text * if i == 0 { 0.5 } else { 0.25 };
            let lvl = i + 1;
            let _ = write!(
                body,
                r#"<a:lvl{lvl}pPr marL="{}" indent="{}" algn="l" {REST}><a:lnSpc><a:spcPct val="{spacing}"/></a:lnSpc><a:spcBef><a:spcPts val="{}"/></a:spcBef><a:buClr>{accent}</a:buClr><a:buFont typeface="Arial"/><a:buChar char="{bullet}"/>{}</a:lvl{lvl}pPr>"#,
                emu(left),
                -emu(hang),
                (before * 100.0).round(),
                run(size, "mn", false)
            );
            let _ = write!(
                other,
                r#"<a:lvl{lvl}pPr marL="{}" algn="l" {REST}>{}</a:lvl{lvl}pPr>"#,
                457_200 * i,
                run(18.0, "mn", false)
            );
        }
        let all = format!(
            "<p:txStyles>{title}<p:bodyStyle>{body}</p:bodyStyle><p:otherStyle>{other}</p:otherStyle></p:txStyles>"
        );
        (all, other)
    }

    fn master(&self) -> Draw<'s> {
        let mut d = Draw::new(self.style, Fill::One(c("back")));
        let content = self.layouts.iter().find(|l| l.key == "content");
        if let Some((title, text)) =
            content.and_then(|l| Some((l.title.as_ref()?, l.texts.first()?)))
        {
            let said = |anchor| Said {
                anchor: Some(anchor),
                pad: Some([0.0, 5.0, 0.0, 5.0]),
                ..Said::default()
            };
            self.placeholder(&mut d, "title", 0, title.at, said(title.anchor));
            self.placeholder(&mut d, "body", 1, text.at, said(Anchor::Top));
            // The master shows all levels.
            if let Some(last) = d.items.last_mut() {
                let one = runs_xml(
                    self.prompts.text,
                    Run::default(),
                    c("accent1"),
                    self.style.lang,
                );
                *last = last.replace(&format!("<a:p>{one}</a:p>"), &self.five_levels());
            }
        }
        self.small(&mut d, true);
        d
    }

    /// The logo on a layout: large on title pages, small at the bottom of the
    /// others.
    fn logo(&self, logo: &Logo, l: &Layout, id: u32) -> String {
        let (w, h) = self.style.size;
        let title = matches!(l.key.as_str(), "title" | "closing");
        let (x, y, most_w, most_h) = match title {
            true => (w * 0.0625, h * 0.055, w * 0.16, h * 0.1),
            false => (w * 0.0625, h * 0.922, w * 0.1, h * 0.05),
        };
        let (a, b) = (f64::from(logo.width.max(1)), f64::from(logo.height.max(1)));
        let k = (most_w / a).min(most_h / b);
        let [x, y, a, b] = [x, y, a * k, b * k].map(emu);
        format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Logo" descr="Logo"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr userDrawn="1"/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{a}" cy="{b}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#
        )
    }

    pub fn build(
        &self,
        name: &str,
        set_name: &str,
        logo: Option<&Logo>,
    ) -> Result<Built, TemplateError> {
        let back = |fill: &Option<Fill>| {
            fill.as_ref().map_or(String::new(), |f| {
                format!("<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>", f.xml())
            })
        };
        let mut p = Parts::default();
        let mut notes = Vec::new();
        let mut speaker = Vec::new();
        const MASTER: &str = "/ppt/slideMasters/slideMaster1.xml";
        const MAIN: &str = "/ppt/presentation.xml";
        let map = r#"<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>"#;

        // Slides first, for what they need of the layouts.
        let mut ids = String::new();
        let slides = &self.recipe.slides;
        if slides.len() > MOST_SLIDES {
            notes.push(format!("Only the first {MOST_SLIDES} slides were made."));
        }
        let empty = [Slide {
            page: "title".into(),
            ..Slide::default()
        }];
        let slides = if slides.is_empty() {
            &empty[..]
        } else {
            &slides[..]
        };
        let mut charts = 0;
        for (i, s) in slides.iter().take(MOST_SLIDES).enumerate() {
            let n = i + 1;
            let part = format!("/ppt/slides/slide{n}.xml");
            let (layout, d) = self.slide(s, n);
            notes.extend(d.notes.iter().map(|t| format!("Slide {n}: {t}")));
            speaker.push(s.notes.trim().to_owned());
            let to = format!("../slideLayouts/slideLayout{}.xml", layout + 1);
            p.link(Some(&part), "rId1", &format!("{REL}/slideLayout"), &to);
            let mut tree = d.tree();
            for (k, chart) in d.charts.iter().enumerate() {
                charts += 1;
                let id = format!("rId{}", k + 2);
                tree = tree.replacen(CHART, &id, 1);
                let to = format!("../charts/chart{charts}.xml");
                p.link(Some(&part), &id, &format!("{REL}/chart"), &to);
                let name = format!("/ppt/charts/chart{charts}.xml");
                let book = format!("Microsoft_Excel_Sheet{charts}.xlsx");
                let to = format!("../embeddings/{book}");
                p.link(Some(&name), "rId1", &format!("{REL}/package"), &to);
                p.part(
                    &name,
                    &format!("{CT}drawingml.chart+xml"),
                    chart.xml.clone(),
                );
                let kind = format!("{CT}spreadsheetml.sheet");
                p.part(
                    &format!("/ppt/embeddings/{book}"),
                    &kind,
                    chart.book.clone(),
                );
            }
            let text = format!("{DECL}<p:sld {NS}><p:cSld>{tree}</p:cSld>{map}</p:sld>");
            p.part(&part, &format!("{CT}presentationml.slide+xml"), text);
            let _ = write!(ids, r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, n + 1);
            let to = format!("slides/slide{n}.xml");
            p.link(
                Some(MAIN),
                &format!("rId{}", n + 1),
                &format!("{REL}/slide"),
                &to,
            );
        }

        let mut layout_ids = String::new();
        for (i, l) in self.layouts.iter().enumerate() {
            let n = i + 1;
            let part = format!("/ppt/slideLayouts/slideLayout{n}.xml");
            let kind = match l.kind {
                "" => r#" userDrawn="1""#.to_owned(),
                k => format!(r#" type="{k}""#),
            };
            let mut tree = l.draw.tree();
            if let Some(logo) = logo.filter(|_| l.key != "blank") {
                let picture = self.logo(logo, l, 9000);
                tree = tree.replace("</p:spTree>", &format!("{picture}</p:spTree>"));
                let to = format!("../media/logo.{}", logo.kind);
                p.link(Some(&part), "rId2", &format!("{REL}/image"), &to);
            }
            let text = format!(
                r#"{DECL}<p:sldLayout {NS}{kind} preserve="1"><p:cSld name="{}">{}{tree}</p:cSld>{map}</p:sldLayout>"#,
                escape(&l.name),
                back(&l.back),
            );
            p.part(&part, &format!("{CT}presentationml.slideLayout+xml"), text);
            let to = "../slideMasters/slideMaster1.xml";
            p.link(Some(&part), "rId1", &format!("{REL}/slideMaster"), to);
            let to = format!("../slideLayouts/slideLayout{n}.xml");
            p.link(
                Some(MASTER),
                &format!("rId{n}"),
                &format!("{REL}/slideLayout"),
                &to,
            );
            let id = 2_147_483_648u64 + n as u64;
            let _ = write!(layout_ids, r#"<p:sldLayoutId id="{id}" r:id="rId{n}"/>"#);
        }
        if let Some(logo) = logo {
            let kind = if logo.kind == "png" { "png" } else { "jpeg" };
            let name = format!("/ppt/media/logo.{}", logo.kind);
            p.part(&name, &format!("image/{kind}"), logo.bytes.clone());
        }
        let after = self.layouts.len() + 1;
        p.link(
            Some(MASTER),
            &format!("rId{after}"),
            &format!("{REL}/theme"),
            "../theme/theme1.xml",
        );
        let (styles, other) = self.styles();
        let behind = self.back("*").or(Some(Fill::One(c("back"))));
        let text = format!(
            r#"{DECL}<p:sldMaster {NS}><p:cSld name="{}">{}{}</p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst>{layout_ids}</p:sldLayoutIdLst>{styles}</p:sldMaster>"#,
            escape(name),
            back(&behind),
            self.master().tree()
        );
        p.part(MASTER, &format!("{CT}presentationml.slideMaster+xml"), text);
        let theme = self.theme(name, set_name, &self.style.sets[0]);
        p.part("/ppt/theme/theme1.xml", &format!("{CT}theme+xml"), theme);

        let next = slides.len().min(MOST_SLIDES) + 2;
        let to = "slideMasters/slideMaster1.xml";
        p.link(Some(MAIN), "rId1", &format!("{REL}/slideMaster"), to);
        for (i, (kind, to)) in [
            ("presProps", "presProps.xml"),
            ("viewProps", "viewProps.xml"),
            ("theme", "theme/theme1.xml"),
            ("tableStyles", "tableStyles.xml"),
        ]
        .into_iter()
        .enumerate()
        {
            p.link(
                Some(MAIN),
                &format!("rId{}", next + i),
                &format!("{REL}/{kind}"),
                to,
            );
        }
        let (w, h) = self.style.size;
        let text = format!(
            r#"{DECL}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="{}" cy="{}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle><a:defPPr><a:defRPr lang="{}"/></a:defPPr>{other}</p:defaultTextStyle></p:presentation>"#,
            emu(w),
            emu(h),
            self.style.lang
        );
        p.part(
            MAIN,
            &format!("{CT}presentationml.presentation.main+xml"),
            text,
        );
        let props = format!("{DECL}<p:presentationPr {NS}/>");
        p.part(
            "/ppt/presProps.xml",
            &format!("{CT}presentationml.presProps+xml"),
            props,
        );
        let props = format!("{DECL}<p:viewPr {NS}/>");
        p.part(
            "/ppt/viewProps.xml",
            &format!("{CT}presentationml.viewProps+xml"),
            props,
        );
        let tables = format!(
            r#"{DECL}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>"#
        );
        p.part(
            "/ppt/tableStyles.xml",
            &format!("{CT}presentationml.tableStyles+xml"),
            tables,
        );
        p.link(
            None,
            "rId1",
            &format!("{REL}/officeDocument"),
            "ppt/presentation.xml",
        );
        let bytes = p.save().map_err(|e| TemplateError::Failed(e.to_string()))?;
        Ok(Built {
            bytes,
            notes,
            speaker,
        })
    }
}

/// The number of the slide, as a field.
fn field(text: &str, lang: &str) -> String {
    format!(
        r#"<a:p><a:fld id="{{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}}" type="slidenum"><a:rPr lang="{lang}"/><a:t>{text}</a:t></a:fld><a:endParaRPr lang="{lang}"/></a:p>"#
    )
}

/// Lines of text for a placeholder; tabs in front lower the level.
pub(super) fn placeholder_text(text: &str, size: Option<f64>, style: &Style) -> String {
    let look = Run {
        size,
        ..Run::default()
    };
    let line = |t: &str| {
        let words = t.trim_start_matches('\t');
        let level = (t.len() - words.len()).min(8);
        let runs = runs_xml(words, look, style.main(), style.lang);
        match level {
            0 => format!("<a:p>{runs}</a:p>"),
            n => format!(r#"<a:p><a:pPr lvl="{n}"/>{runs}</a:p>"#),
        }
    };
    text.split('\n').map(line).collect()
}

/// The places on each page where text lies on an ornament and got a pale box
/// to be read.
pub(super) fn covered(recipe: &Recipe) -> Vec<(String, [f64; 4])> {
    let (style, _) = style_of(recipe);
    let all = Builder::new(recipe, &style, None).layouts;
    let on = |l: &Layout| {
        let places = l.draw.behind.iter().map(|b| [b.0, b.1, b.2, b.3]);
        places.map(|p| (l.key.clone(), p)).collect::<Vec<_>>()
    };
    all.iter().flat_map(on).collect()
}

/// A presentation from a recipe, with what was made smaller or left out.
pub(super) fn make(
    recipe: &Recipe,
    logo: Option<&Logo>,
    set: usize,
) -> Result<(Presentation, PptxFile, Vec<String>), TemplateError> {
    let (mut style, mut sets) = style_of(recipe);
    // All sets were made readable together; the one wanted comes first.
    let set = if set < sets.len() { set } else { 0 };
    style.sets.rotate_left(set);
    sets.rotate_left(set);
    let name = match recipe.name.trim() {
        "" => "Template",
        name => name,
    };
    let built = Builder::new(recipe, &style, None).build(name, &sets[0], logo)?;
    let failed = |e: String| TemplateError::Failed(e);
    let (mut pres, mut file) = ed_pptx::open(&built.bytes).map_err(|e| failed(e.to_string()))?;
    recipe
        .about()
        .put_in(&mut file)
        .map_err(|e| failed(e.to_string()))?;
    let ids = pres.slide_ids().to_vec();
    for (slide, text) in ids.into_iter().zip(built.speaker) {
        if !text.is_empty() {
            let notes = Some(text);
            pres.apply(&SlideOp::SetNotes { slide, notes })
                .map_err(|e| failed(e.to_string()))?;
        }
    }
    Ok((pres, file, built.notes))
}
