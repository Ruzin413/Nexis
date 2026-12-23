//! Fancy text: letters with an outline, a shadow or a gradient, and text
//! that is stretched and bent into a form.

use ed_model::doc::{
    Align, CharFormat, CharProp, Color as DocColor, Inline, Paragraph, Place, Placement, Pos,
    RichText, Shape, ShapeFill, ShapeLine, Wrap,
};
use ed_model::slides::{Fill, LetterFill, LetterLook, Shadow, ShadowSetting, Warp};
use ed_render::{Item, PathCmd, Point, Rect, path_bounds};
use ed_shapes::{Piece, TextLine, bend, see_through};
use ed_text::{Shaper, StyledRun};

use super::DocEditor;
use super::core::Core;
use super::edit::Plan;
use super::objects::box_area;
use super::objects_edit::units;
use super::objects_effects;
use super::objects_form::{gradient, shadow_offset, stroke};
use super::objects_paint::rgb;
use super::para::GlyphRun;
use super::runs::{emu, is_complex, style_of};

/// Undo merge key of the steps that make fancy text.
const FANCY: u64 = 0x_FA_4C_79;
/// What stands in new fancy text until something is typed.
const SAMPLE: &str = "Your text here";
/// Half-points.
const SIZE: u32 = 72;
/// Longer selections are not headings; they stay in the text.
const LONGEST: usize = 200;
/// Bent text has lines only where its paragraphs end.
const ENDLESS: f32 = 8_000.0;

/// The outline of one letter, or of letters that belong together.
struct Letter {
    cmds: Vec<PathCmd>,
    color: u32,
    look: Option<std::sync::Arc<LetterLook>>,
}

fn moved(cmds: Vec<PathCmd>, by: Point) -> impl Iterator<Item = PathCmd> {
    cmds.into_iter()
        .map(move |c| c.map(|p| Point::new(p.x + by.x, p.y + by.y)))
}

impl<S: Shaper> Core<S> {
    /// The shadows of letters, which lie under all of them.
    fn shadows(&self, letters: &[Letter], out: &mut Vec<Item>) {
        for l in letters {
            let Some(s) = l.look.as_ref().and_then(|e| shadow_of(e)) else {
                continue;
            };
            let Some(bounds) = path_bounds(&l.cmds) else {
                continue;
            };
            let (color, alpha) = (self.doc.color_rgb(&s.color), s.alpha as f32 / 1e5);
            let cast = ed_shapes::shadow(color, alpha, emu(s.blur), &l.cmds, bounds, false);
            out.extend(shadow_offset(s, (0.0, [false; 2])).items(&cast));
        }
    }

    /// Glow and reflection, which lie under everything else.
    fn effects_below(
        &self,
        look: &LetterLook,
        color: u32,
        letters: &[Letter],
        baseline: f32,
        out: &mut Vec<Item>,
    ) {
        if look.glow.is_none() && look.reflection.is_none() {
            return;
        }
        let all: Vec<PathCmd> = letters.iter().flat_map(|l| l.cmds.clone()).collect();
        if let Some(r) = &look.reflection {
            objects_effects::reflection(r, color, &all, baseline, out);
        }
        if let Some(g) = &look.glow {
            objects_effects::glow(&self.doc, g, &all, out);
        }
    }

    fn outlines(&self, letters: &[Letter], out: &mut Vec<Item>) {
        for l in letters {
            if let Some(line) = l.look.as_ref().and_then(|e| line_of(e)) {
                stroke(&self.doc, &line, &l.cmds, out);
            }
        }
    }

    /// Letters of a line with effects. `color` is that of a tracked change,
    /// which takes the place of a gradient.
    pub(crate) fn paint_looks(
        &self,
        look: &std::sync::Arc<LetterLook>,
        origin: Point,
        run: &GlyphRun,
        (color, changed): (u32, bool),
        out: &mut Vec<Item>,
    ) {
        let letters: Vec<Letter> = (run.glyphs.iter())
            .map(|g| {
                let cmds = self.shaper.outline(g.font, g.id, run.size);
                let by = Point::new(origin.x + g.x, origin.y + g.y);
                Letter {
                    cmds: moved(cmds, by).collect(),
                    color,
                    look: Some(look.clone()),
                }
            })
            .collect();
        self.effects_below(look, color, &letters, origin.y, out);
        self.shadows(&letters, out);
        match &look.fill {
            Some(LetterFill::None) if !changed => {}
            Some(LetterFill::Gradient(g)) if !changed => {
                let boxes = letters.iter().filter_map(|l| path_bounds(&l.cmds));
                let Some(all) = boxes.reduce(joined) else {
                    return;
                };
                for l in letters.iter().filter(|l| !l.cmds.is_empty()) {
                    gradient(&self.doc, g, &l.cmds, all, out);
                }
            }
            // As text, so that it can be found in a PDF.
            _ => out.push(Item::Glyphs {
                origin,
                size: run.size,
                color: rgb(color),
                glyphs: run.glyphs.clone(),
            }),
        }
        self.outlines(&letters, out);
    }

    /// The text of a shape in the form of `warp`.
    pub(crate) fn draw_bent(
        &mut self,
        s: &Shape,
        warp: &Warp,
        frame: Rect,
        flip: [bool; 2],
        shown: (usize, usize),
    ) -> Option<Vec<Item>> {
        let form = ed_shapes::warp(&warp.name)?;
        let area = box_area(s, frame, flip);
        let (letters, lines, align) = self.in_box(s.text?, (0.0, 0.0, ENDLESS), s, |c| {
            if c.items.iter().any(|i| i.shown.is_some()) {
                c.shown = Some(shown);
            }
            c.letters_and_lines()
        });
        let bent = bend(form, area, &warp.adjusts, &lines, align);
        let bent = bent.into_iter().flatten();
        let letters: Vec<Letter> = letters
            .into_iter()
            .zip(bent)
            .map(|(l, cmds)| Letter { cmds, ..l })
            .filter(|l| !l.cmds.is_empty())
            .collect();
        let mut out = Vec::new();
        self.shadows(&letters, &mut out);
        for l in &letters {
            match l.look.as_ref().and_then(|e| e.fill.as_ref()) {
                Some(LetterFill::None) => {}
                Some(LetterFill::Gradient(g)) => gradient(&self.doc, g, &l.cmds, area, &mut out),
                None => out.push(Item::Path {
                    cmds: l.cmds.clone(),
                    color: see_through(l.color, 1.0),
                    stroke: None,
                }),
            }
        }
        self.outlines(&letters, &mut out);
        Some(out)
    }

    /// What the flow in the fields holds, for bending: each letter without
    /// its outline, the lines with them, and where short lines stand.
    fn letters_and_lines(&mut self) -> (Vec<Letter>, Vec<TextLine>, f32) {
        let mut letters = Vec::new();
        let mut lines = Vec::new();
        let mut align = None;
        for i in 0..self.items.len() {
            self.ensure_item(i);
            let (id, top) = (self.items[i].id, self.item_top(i) as f32);
            let Some(p) = self.doc.paragraph(id) else {
                continue;
            };
            align.get_or_insert_with(|| match self.doc.resolve_para(&p.format).align {
                Some(Align::Center | Align::Distribute) => 0.5,
                Some(Align::Right) => 1.0,
                _ => 0.0,
            });
            // The line over Devanagari has to stay in one piece.
            let bends = p.text.text.chars().any(|c| is_complex(c, false));
            let Some(l) = self.layouts.get(&id) else {
                continue;
            };
            for line in &l.lines {
                let base = top + line.top + line.baseline;
                let mut pieces: Vec<Piece> = Vec::new();
                let glyphs = line
                    .glyphs
                    .iter()
                    .flat_map(|r| r.glyphs.iter().map(move |g| (r, g)));
                let ends = glyphs.clone().skip(1).map(|(_, g)| Some(g.x));
                for ((r, g), end) in glyphs.zip(ends.chain([None])) {
                    let cmds = self.shaper.outline(g.font, g.id, r.size);
                    let by = Point::new(g.x, base + g.y);
                    let cmds: Vec<PathCmd> = moved(cmds, by).collect();
                    let reach = path_bounds(&cmds).map_or(g.x, |b| b.x + b.w);
                    let to = end.unwrap_or(reach).max(g.x);
                    match pieces.last_mut() {
                        // A sign on the letter before it.
                        Some(last) if !bends && g.x < last.x.1 - 0.01 => {
                            last.cmds.extend(cmds);
                            last.x.1 = last.x.1.max(to);
                        }
                        _ => {
                            let paint = l.paints.get(r.paint);
                            letters.push(Letter {
                                cmds: Vec::new(),
                                color: paint.map_or(0, |p| p.color),
                                look: paint.and_then(|p| p.look.clone()),
                            });
                            pieces.push(Piece {
                                cmds,
                                x: (g.x, to),
                                bends,
                            });
                        }
                    }
                }
                lines.push(TextLine {
                    pieces,
                    baseline: base,
                    descent: (line.natural - line.baseline).max(0.0),
                });
            }
        }
        (letters, lines, align.unwrap_or(0.0))
    }

    /// How wide `text` is in one line.
    fn text_width(&mut self, text: &str, format: &CharFormat) -> f32 {
        let f = self.doc.resolve_char(&Default::default(), format);
        let eff = self.doc.effective_char(&f);
        let complex = text.chars().any(|c| is_complex(c, false));
        let (style, _) = style_of(&self.shaper, &mut self.fonts, &eff, complex);
        let len = text.len();
        self.shaper
            .shape_runs(text, &[StyledRun { len, style }])
            .width
    }
}

fn joined(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.w).max(b.x + b.w);
    let bottom = (a.y + a.h).max(b.y + b.h);
    Rect::new(x, y, right - x, bottom - y)
}

impl<S: Shaper> DocEditor<S> {
    /// Puts large text with these looks on the page: the selected words, or
    /// some to type over.
    pub fn insert_fancy(&mut self, color: DocColor, look: LetterLook) -> bool {
        self.core.settle();
        let (a, b) = self.core.ordered();
        let picked = match a.block == b.block {
            true => self.core.para_text(a.block)[a.offset..b.offset].to_string(),
            false => String::new(),
        };
        let own = picked.trim();
        let is_heading = !own.is_empty()
            && own.len() <= LONGEST
            && !own.contains(|c: char| c == ed_model::doc::OBJECT || c.is_control());
        let format = fancy_format(color, look);
        let text = if is_heading { own } else { SAMPLE };
        let width = self.core.text_width(text, &format);
        let shape = Shape {
            name: "Fancy Text".into(),
            // Letters reach a little over their width.
            width: units(width.ceil() + 4.0) + 2 * 91_440,
            height: units(64.0),
            fill: ShapeFill::None,
            line: None,
            grow: true,
            text_place: Place::Start,
            placement: Some(Placement {
                wrap: Wrap::TopAndBottom,
                ..Placement::default()
            }),
            ..Shape::default()
        };
        self.history.end_merge();
        if is_heading {
            let plan = self.core.plan_put(a, b, RichText::default());
            if self.run("Fancy text", Some(FANCY), plan).is_err() {
                return false;
            }
        }
        let dress = |p: &mut Paragraph| {
            p.format.align = Some(Align::Center);
            p.format.space_after = Some(0);
            for s in &mut p.text.spans {
                s.format = format.clone();
            }
        };
        self.put_shape("Fancy text", Some(FANCY), shape, None, Some(text), &dress)
    }

    /// Bends the text of the selected shape into a form, or makes it
    /// straight again.
    pub fn bend_object(&mut self, form: Option<&str>) -> bool {
        let form = form.filter(|f| ed_shapes::warp(f).is_some());
        self.change_shapes("Bend text", |s| {
            if s.text.is_none() {
                return;
            }
            // A bent text fills its shape, whatever size that has.
            s.grow &= form.is_none();
            s.warp = form.map(|f| Warp {
                name: f.to_string(),
                adjusts: Vec::new(),
            });
        })
    }

    /// The form that the text of the selected shape is bent into.
    pub fn object_bend(&self) -> Option<&str> {
        match self.selected_object()? {
            Inline::Shape(s) => s.warp.as_ref().map(|w| w.name.as_str()),
            _ => None,
        }
    }

    /// Gives all text of the selected shape other looks, or with `None` its
    /// plain ones.
    pub fn dress_text(&mut self, look: Option<(DocColor, LetterLook)>) -> bool {
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(Inline::Shape(s)) = self.core.doc.object_at(at) else {
            return false;
        };
        let props = match look {
            Some((color, look)) => {
                vec![
                    CharProp::Color(Some(color)),
                    CharProp::Look(Some(look.into())),
                ]
            }
            None => vec![CharProp::Color(None), CharProp::Look(None)],
        };
        let mut ops = Vec::new();
        for id in s.boxes() {
            let story = ed_model::doc::Container::Box(id);
            for b in self.core.doc.paragraphs_of(story) {
                let Some(p) = self.core.doc.paragraph(b) else {
                    continue;
                };
                if !p.text.is_empty() {
                    ops.push(ed_model::doc_ops::DocOp::FormatText {
                        at: Pos::new(b, 0),
                        len: p.text.len(),
                        props: props.clone(),
                    });
                }
            }
        }
        if ops.is_empty() {
            return false;
        }
        self.history.end_merge();
        let plan = Plan::new(ops, super::objects_edit::covering(at));
        let done = self.run("Text look", None, plan).is_ok();
        self.history.end_merge();
        done
    }
}

fn fancy_format(color: DocColor, look: LetterLook) -> CharFormat {
    CharFormat {
        size: Some(SIZE),
        size_cs: Some(SIZE),
        color: Some(color),
        look: (!look.is_plain()).then(|| look.into()),
        ..CharFormat::default()
    }
}

fn shadow_of(look: &LetterLook) -> Option<&Shadow> {
    match look.shadow.as_ref()? {
        ShadowSetting::On(s) => Some(s),
        ShadowSetting::Off => None,
    }
}

/// The line around letters.
fn line_of(look: &LetterLook) -> Option<ShapeLine> {
    let l = look.outline.as_ref()?;
    let Some(Fill::Solid(color)) = &l.fill else {
        return None;
    };
    Some(ShapeLine {
        color: color.clone(),
        width: l.width.unwrap_or(9_525),
        dash: l
            .dash
            .as_deref()
            .map_or_else(Default::default, ed_shapes::Dash::from_name),
        ..ShapeLine::default()
    })
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{Block, Color, Container, ParaFormat};
    use ed_text::FakeShaper;

    use super::*;

    fn editor(text: &str) -> DocEditor<FakeShaper> {
        let mut doc = ed_model::doc::Doc::default();
        let p = Paragraph::new(text, ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(1200.0);
        e
    }

    fn look() -> LetterLook {
        LetterLook {
            outline: Some(ed_model::slides::Outline {
                width: Some(12_700),
                fill: Some(Fill::Solid(Color::Rgb(0x11_22_33))),
                ..Default::default()
            }),
            ..LetterLook::default()
        }
    }

    fn shape(e: &DocEditor<FakeShaper>) -> Shape {
        match e.selected_object().or(e.open_shape()) {
            Some(Inline::Shape(s)) => s.clone(),
            o => panic!("{o:?}"),
        }
    }

    /// Every outline that is drawn, with its colour and line width.
    fn paths(items: &[Item], out: &mut Vec<(Rect, u32, Option<f32>)>) {
        for i in items {
            match i {
                Item::Path {
                    cmds,
                    color,
                    stroke,
                } => out.extend(path_bounds(cmds).map(|b| (b, color.0 >> 8, *stroke))),
                Item::Rotated { items, .. } => paths(items, out),
                Item::Layer(l) => paths(&l.items, out),
                _ => {}
            }
        }
    }

    #[test]
    fn selected_words_become_fancy_and_bend() {
        let mut e = editor("Great नदी plans");
        let id = e.doc().body()[0];
        e.select(super::super::Selection {
            anchor: Pos::new(id, 0),
            head: Pos::new(id, "Great".len()),
        });
        assert!(e.insert_fancy(Color::Rgb(0xFF_00_00), look()));
        let s = shape(&e);
        let in_box = e.doc().paragraphs_of(Container::Box(s.text.unwrap()));
        let p = e.doc().paragraph(in_box[0]).unwrap();
        assert_eq!(p.text.text, "Great");
        assert_eq!(p.text.spans[0].format.look.as_deref(), Some(&look()));
        let body = e.doc().paragraph(id).unwrap().text.text.clone();
        assert!(body.ends_with(" नदी plans") && !body.contains("Great"));

        e.leave_box();
        assert!(e.bend_object(Some("textPlain")));
        assert_eq!(e.object_bend(), Some("textPlain"));
        let (s, mut drawn) = (shape(&e), Vec::new());
        paths(&e.display_list().items, &mut drawn);
        let red: Vec<_> = drawn.iter().filter(|p| p.1 == 0xFF_00_00).collect();
        assert_eq!(red.len(), 5, "a path for each letter");
        let lines = drawn.iter().filter(|p| p.1 == 0x11_22_33);
        assert!(
            lines
                .clone()
                .all(|p| p.2.is_some_and(|w| (w - 4.0 / 3.0).abs() < 0.01))
        );
        assert_eq!(lines.count(), 5);
        // It fills the shape, but for its margins: 0.1 inch at the sides.
        let all = red.iter().map(|p| p.0).reduce(joined).unwrap();
        assert!((all.w - (emu(s.width) - 19.2)).abs() < 0.5, "{all:?}");
        assert!((all.h - (emu(s.height) - 9.6)).abs() < 0.5, "{all:?}");

        assert!(e.undo());
        assert_eq!(e.object_bend(), None);
        assert!(e.undo());
        assert_eq!(e.doc().paragraph(id).unwrap().text.text, "Great नदी plans");
        assert!(!e.can_undo());
    }

    #[test]
    fn all_text_of_a_shape_gets_the_look() {
        let mut e = editor("नदी");
        assert!(e.insert_fancy(Color::Rgb(0), LetterLook::default()));
        e.leave_box();
        assert!(e.dress_text(Some((Color::Rgb(0x44_55_66), look()))));
        let story = Container::Box(shape(&e).text.unwrap());
        let b = e.doc().paragraphs_of(story)[0];
        let f = e.doc().paragraph(b).unwrap().text.spans[0].format.clone();
        assert_eq!(f.color, Some(Color::Rgb(0x44_55_66)));
        assert_eq!((f.look.as_deref(), f.size), (Some(&look()), Some(SIZE)));
        assert!(e.dress_text(None));
        let f = &e.doc().paragraph(b).unwrap().text.spans[0].format;
        assert_eq!((&f.look, &f.color), (&None, &None));
    }
}
