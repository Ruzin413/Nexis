//! Diagrams in a document: a list drawn as one group of ordinary shapes. The
//! list and the kind of diagram are read back from the group itself, by the
//! names of its shapes and their text, as for diagrams on slides. So the
//! list is right as well after somebody typed into the shapes, here or in
//! Word.

use std::cell::RefCell;
use std::collections::HashMap;

use ed_model::doc::{
    Align, Block, BlockId, BoxId, CharFormat, Color, Container, Doc, Emu, Fragment, GroupPart,
    Inline, Level, LineSpacing, NumFormat, ParaFormat, Paragraph, Place, Pos, RichText, Shape,
    ShapeFill, ShapeGroup, ShapeLine, ThemeColor,
};
use ed_model::doc_ops::DocOp;
use ed_render::Rect;
use ed_shapes::{Diagram, DiagramShape, Entry, Paint, diagram};
use ed_text::{RunStyle, Shaper, StyledRun};

use super::DocEditor;
use super::edit::Plan;
use super::objects_edit::covering;
use crate::frame::emu;

/// Undo merge key for typing in the list.
const LIST: u64 = 0x_D1_A6_4A;
/// What the name of the group starts with; the kind follows.
const NAME: &str = "Diagram: ";
/// At the end of the name when every branch has a colour of its own.
const MANY_COLORS: &str = ", many colors";
/// Of light text on a fill; below this dark text is easier to read.
const CONTRAST: f32 = 3.0;
/// The size at which text is measured, in pixels.
const MEASURED: f32 = 100.0;
/// No diagram is readable with more; the rest of a long text stays out.
pub const MOST_ENTRIES: usize = 200;
/// The size of a new diagram, if the column is as wide.
const SIZE: [Emu; 2] = [5_486_400, 3_200_400];

/// What a diagram shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocDiagram {
    pub kind: Diagram,
    pub entries: Vec<Entry>,
    pub many_colors: bool,
}

impl DocDiagram {
    fn name(&self) -> String {
        let colors = if self.many_colors { MANY_COLORS } else { "" };
        format!("{NAME}{}{colors}", self.kind.label())
    }

    /// What a screen reader says.
    fn description(&self) -> String {
        let texts = self.entries.iter().map(|e| e.text.trim());
        let texts: Vec<&str> = texts.filter(|t| !t.is_empty()).collect();
        format!("{}: {}", self.kind.label(), texts.join(", "))
    }

    /// The list in a group that was made here.
    pub fn of(doc: &Doc, shape: &Shape) -> Option<DocDiagram> {
        let group = shape.group.as_ref()?;
        let name = shape.name.strip_prefix(NAME)?;
        let (name, many_colors) = match name.strip_suffix(MANY_COLORS) {
            Some(n) => (n, true),
            None => (name, false),
        };
        let kind = Diagram::all().find(|d| d.label() == name)?;
        let mut found: Vec<(usize, Vec<Entry>)> = Vec::new();
        for part in &group.parts {
            let Inline::Shape(s) = &part.object else {
                continue;
            };
            let (Some((number, level)), Some(id)) = (item_of(&s.name), s.text) else {
                continue;
            };
            let blocks = doc.children(Container::Box(id)).unwrap_or_default();
            let mut first = None;
            let entries = blocks.iter().filter_map(|b| doc.paragraph(*b)).map(|p| {
                let own = p.format.list_level.unwrap_or(0);
                let first = *first.get_or_insert(own);
                Entry {
                    text: p.text.text.clone(),
                    level: (level + own).saturating_sub(first).min(8),
                }
            });
            found.push((number, entries.collect()));
        }
        found.sort_by_key(|f| f.0);
        let mut entries: Vec<Entry> = found.into_iter().flat_map(|f| f.1).collect();
        entries.truncate(MOST_ENTRIES);
        Some(DocDiagram {
            kind,
            entries,
            many_colors,
        })
    }
}

fn item_name(entry: usize, level: u8) -> String {
    match level {
        0 => format!("Item {}", entry + 1),
        l => format!("Item {}, level {}", entry + 1, l + 1),
    }
}

/// The number of the first entry in a shape, and its level.
fn item_of(name: &str) -> Option<(usize, u8)> {
    let name = name.strip_prefix("Item ")?;
    let (number, level) = match name.split_once(", level ") {
        Some((n, l)) => (n, l.parse::<u8>().ok()?.checked_sub(1)?),
        None => (name, 0),
    };
    Some((number.parse().ok()?, level.min(8)))
}

pub(super) fn theme(color: ThemeColor, tint: Option<u8>) -> Color {
    Color::Theme {
        color,
        tint,
        shade: None,
    }
}

/// How bright a colour is for the eye, 0 to 1.
fn light(rgb: u32) -> f32 {
    let part = |shift: u32| {
        let v = ((rgb >> shift) & 0xFF) as f32 / 255.0;
        match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The first of the two colours that can be read on `fill`, or else the
/// better one.
pub(super) fn readable(doc: &Doc, fill: &Color, wanted: [ThemeColor; 2]) -> ThemeColor {
    let fill = doc.color_rgb(fill);
    let on = |c: ThemeColor| contrast(doc.color_rgb(&theme(c, None)), fill);
    if on(wanted[0]) >= CONTRAST || on(wanted[0]) >= on(wanted[1]) {
        wanted[0]
    } else {
        wanted[1]
    }
}

/// How a text wraps, worked out from the widths of its words: a diagram
/// asks for many sizes, and all of them follow from one.
struct Words {
    widths: Vec<f32>,
    space: f32,
    line: f32,
}

impl Words {
    fn fit(&self, size: f32, width: f32) -> (f32, f32) {
        let k = size / MEASURED;
        let (mut lines, mut x, mut widest) = (1, 0.0f32, 0.0f32);
        for w in &self.widths {
            let w = w * k;
            let next = if x > 0.0 { x + self.space * k + w } else { w };
            x = if x > 0.0 && next > width {
                lines += 1;
                w
            } else {
                next
            };
            widest = widest.max(x);
        }
        // A little room for rounding, and for other programs.
        (widest * 1.02, lines as f32 * self.line * k)
    }
}

/// The shapes of a diagram as they are made: ops for their texts, and the
/// numbers still free.
struct Making<'a> {
    doc: &'a mut Doc,
    list: &'a DocDiagram,
    next_box: u32,
    /// The bullets of its lists, if it has any.
    bullets: Option<u32>,
    ops: Vec<DocOp>,
}

impl Making<'_> {
    fn bullets(&mut self) -> u32 {
        if let Some(n) = self.bullets {
            return n;
        }
        let (n, ops) = self
            .doc
            .add_list(vec![Level::new(NumFormat::Bullet, "•"); 9]);
        self.ops.extend(ops);
        self.bullets = Some(n);
        n
    }

    fn part(&mut self, s: &DiagramShape, name: String) -> GroupPart {
        use ThemeColor::*;
        let f = s.frame;
        let tone = if self.list.many_colors { s.tone % 6 } else { 0 };
        let accent = [Accent1, Accent2, Accent3, Accent4, Accent5, Accent6][tone];
        let own = theme(accent, None);
        let on_accent = readable(self.doc, &own, [Light1, Dark1]);
        let line = |color: Color, width: Emu| {
            Some(ShapeLine {
                color,
                width,
                ..ShapeLine::default()
            })
        };
        let edge = line(theme(Background1, None), 12_700);
        let (fill, outline, text, clear) = match s.paint {
            Paint::Strong => (Some(own), edge, on_accent, 0),
            Paint::Light => {
                let fill = theme(accent, Some(64));
                let text = readable(self.doc, &fill, [Dark1, Light1]);
                (Some(fill), None, text, 0)
            }
            Paint::Clear => (Some(own), edge, Text1, 50_000),
            Paint::Framed => (Some(theme(Background1, None)), line(own, 19_050), Text1, 0),
            Paint::Arrow => (Some(theme(accent, Some(153))), None, Text1, 0),
            Paint::Line => (None, line(own, 19_050), Text1, 0),
            Paint::Bare => (None, None, Text1, 0),
            Paint::Over => (None, None, on_accent, 0),
        };
        let id = (!s.entries.is_empty()).then(|| self.text(s, text));
        let (side, above) = (emu(s.size * 0.35), emu(s.size * 0.2));
        let shape = Shape {
            form: s.preset.into(),
            adjusts: s.adjusts.clone(),
            width: emu(f.w),
            height: emu(f.h),
            rotation: (s.turn * 60_000.0).round() as i32,
            flip: [false, s.flip_v],
            placement: None,
            fill: fill.map_or(ShapeFill::None, ShapeFill::Solid),
            clear,
            line: outline,
            text: id,
            text_color: id.map(|_| theme(text, None)),
            insets: [side, above, side, above],
            text_place: match s.is_list {
                true => Place::Start,
                false => Place::Center,
            },
            name,
            ..Shape::default()
        };
        GroupPart {
            x: emu(f.x),
            y: emu(f.y),
            object: Inline::Shape(shape),
        }
    }

    /// The text of a shape, in a container of its own.
    fn text(&mut self, s: &DiagramShape, color: ThemeColor) -> BoxId {
        let list = self.list;
        let base = list.entries[s.entries[0]].level;
        // Pixels to half points.
        let size = Some(((s.size * 1.5).round() as u32).max(2));
        let chars = CharFormat {
            size,
            size_cs: size,
            color: Some(theme(color, None)),
            ..CharFormat::default()
        };
        let mut blocks = Fragment::default();
        for i in &s.entries {
            let e = &list.entries[*i];
            let deep = e.level.saturating_sub(base);
            let mut format = ParaFormat {
                align: Some(Align::Center),
                space_before: Some(0),
                space_after: Some(0),
                line_spacing: Some(LineSpacing::Auto(240)),
                ..ParaFormat::default()
            };
            if s.is_list {
                let twips = |v: f32| Some((v * s.size * 15.0).round() as i32);
                format.align = Some(Align::Left);
                format.list = Some(self.bullets());
                format.indent_left = twips(0.8 + 0.7 * f32::from(deep));
                format.indent_first = twips(-0.8);
            }
            format.list_level = (deep > 0 || s.is_list).then_some(deep);
            let id = self.doc.new_block_id();
            blocks.top.push(id);
            let paragraph = Paragraph {
                text: RichText::plain(&e.text, chars.clone()),
                format,
            };
            blocks.blocks.push((id, Block::Paragraph(paragraph)));
        }
        let id = BoxId(self.next_box);
        self.next_box += 1;
        self.ops.push(DocOp::InsertBlocks {
            parent: Container::Box(id),
            after: None,
            blocks,
        });
        id
    }
}

/// Colours somebody gave to a shape of the diagram stay when it is drawn
/// anew: where `old` is not as it was `drawn`, `new` gets what it has.
fn keep_look(old: &Shape, drawn: &Shape, new: &mut Shape) {
    if (&old.fill, old.clear) != (&drawn.fill, drawn.clear) {
        (new.fill, new.clear) = (old.fill.clone(), old.clear);
    }
    if old.line != drawn.line {
        new.line = old.line.clone();
    }
    if old.shadow != drawn.shadow {
        new.shadow = old.shadow.clone();
    }
}

impl<S: Shaper> DocEditor<S> {
    /// The shapes of a diagram in a frame of this size, back to front, with
    /// their names.
    fn diagram_shapes(
        &mut self,
        list: &DocDiagram,
        [w, h]: [Emu; 2],
    ) -> Vec<(DiagramShape, String)> {
        let name = self.core.doc.theme.minor.latin.clone();
        let family = self.core.fonts.get(&self.core.shaper, &name).family;
        let shaper = &self.core.shaper;
        let size_of = |text: &str| {
            let style = RunStyle {
                family,
                ..RunStyle::new(MEASURED)
            };
            let runs = [StyledRun {
                len: text.len(),
                style,
            }];
            let s = shaper.shape_runs(text, &runs);
            (s.width, s.ascent + s.descent)
        };
        let words: RefCell<HashMap<String, Words>> = RefCell::default();
        let measure = |text: &str, size: f32, width: f32| {
            let mut words = words.borrow_mut();
            if !words.contains_key(text) {
                let widths = text.split_whitespace().map(|w| size_of(w).0).collect();
                let (space, line) = size_of(" ");
                let line = line.max(size_of(text).1);
                let new = Words {
                    widths,
                    space,
                    line,
                };
                words.insert(text.to_owned(), new);
            }
            words[text].fit(size, width)
        };
        let px = |e: Emu| super::runs::emu(e);
        let frame = Rect::new(0.0, 0.0, px(w), px(h));
        let mut plain = 0;
        let shapes = diagram(list.kind, &list.entries, frame, &measure).into_iter();
        shapes
            .map(|s| {
                let name = match s.entries.first() {
                    Some(e) => item_name(*e, list.entries[*e].level),
                    None => {
                        plain += 1;
                        let what = match s.paint {
                            Paint::Arrow => "Arrow",
                            Paint::Line => "Line",
                            _ => "Shape",
                        };
                        format!("{what} {plain}")
                    }
                };
                (s, name)
            })
            .collect()
    }

    /// The group of a diagram, and the operations that make its texts.
    fn diagram_group(
        &mut self,
        list: &DocDiagram,
        size: [Emu; 2],
        bullets: Option<u32>,
    ) -> (Shape, Vec<DocOp>) {
        let shapes = self.diagram_shapes(list, size);
        let next_box = self.core.doc.new_box_id().0;
        let mut making = Making {
            doc: &mut self.core.doc,
            list,
            next_box,
            bullets,
            ops: Vec::new(),
        };
        let parts = shapes.into_iter().map(|(s, name)| making.part(&s, name));
        let parts = parts.collect();
        let shape = Shape {
            width: size[0],
            height: size[1],
            placement: None,
            fill: ShapeFill::None,
            line: None,
            name: list.name(),
            description: list.description(),
            group: Some(ShapeGroup {
                space: [0, 0, size[0], size[1]],
                parts,
            }),
            ..Shape::default()
        };
        (shape, making.ops)
    }

    /// Puts a diagram into the line at the caret, selected. The selected
    /// text becomes its list; without any it is a short one to change.
    pub fn insert_diagram(&mut self, kind: Diagram) -> bool {
        let entries = self.selected_entries().unwrap_or_else(|| {
            let texts = ["First point", "Second point", "Third point"];
            let entry = |t: &str| Entry {
                text: t.into(),
                level: 0,
            };
            texts.map(entry).into()
        });
        self.put_diagram(kind, entries, SIZE[1])
    }

    /// The same with this list, and no higher than it needs.
    pub fn insert_diagram_of(&mut self, kind: Diagram, entries: Vec<Entry>) -> bool {
        let details = entries.iter().any(|e| e.level > 0);
        let high = match kind {
            // One row of boxes.
            Diagram::Process | Diagram::Chevrons if !details => SIZE[1] / 2,
            Diagram::Timeline if !details => SIZE[1] * 2 / 3,
            _ => SIZE[1],
        };
        self.put_diagram(kind, entries, high)
    }

    fn put_diagram(&mut self, kind: Diagram, entries: Vec<Entry>, high: Emu) -> bool {
        let list = DocDiagram {
            kind,
            entries,
            many_colors: false,
        };
        if matches!(self.core.story, Container::Box(_) | Container::Note(_)) {
            self.close_header();
        }
        let room = emu(self.core.sheet(0).column).max(360_000);
        let width = SIZE[0].min(room);
        let size = [width, width * high / SIZE[0]];
        let (shape, ops) = self.diagram_group(&list, size, None);
        self.insert_objects("Insert diagram", vec![Inline::Shape(shape)], ops) == 1
    }

    /// The paragraphs that are selected as a list, by their indents.
    fn selected_entries(&self) -> Option<Vec<Entry>> {
        let (a, b) = self.core.ordered();
        if a.block == b.block {
            return None;
        }
        let ids: Vec<BlockId> = self.core.paras_between(a.block, b.block);
        let mut entries: Vec<Entry> = ids
            .iter()
            .filter_map(|id| {
                let p = self.core.doc.paragraph(*id)?;
                let from = if *id == a.block { a.offset } else { 0 };
                let to = if *id == b.block {
                    b.offset
                } else {
                    p.text.len()
                };
                let text = p.text.text.get(from..to)?;
                let text = text.replace([ed_model::doc::OBJECT, ed_model::doc::LINE_BREAK], " ");
                let level = self.core.doc.list_of(*id).map_or(0, |l| l.1);
                let text = text.trim().to_string();
                (!text.is_empty()).then_some(Entry { text, level })
            })
            .collect();
        entries.truncate(MOST_ENTRIES);
        (!entries.is_empty()).then_some(entries)
    }

    /// Where the selected diagram is, itself or the one whose text is being
    /// edited.
    fn diagram_at(&self) -> Option<Pos> {
        match self.box_open() {
            Some(id) => self.core.objects.shapes.get(&id).copied(),
            None => self.core.chosen_object(),
        }
    }

    /// The diagram that is selected or being typed in.
    pub fn diagram(&self) -> Option<DocDiagram> {
        let Inline::Shape(s) = self.core.doc.object_at(self.diagram_at()?)? else {
            return None;
        };
        DocDiagram::of(&self.core.doc, s)
    }

    /// Draws the selected diagram anew, for this list. What was typed in one
    /// go is one undo step.
    pub fn set_diagram(&mut self, list: &DocDiagram, typing: bool) -> bool {
        let Some(at) = self.diagram_at() else {
            return false;
        };
        if self.box_open().is_some() {
            self.leave_box();
        }
        let Some(Inline::Shape(old)) = self.core.doc.object_at(at).cloned() else {
            return false;
        };
        let Some(was) = DocDiagram::of(&self.core.doc, &old) else {
            return false;
        };
        if was == *list {
            return true;
        }
        let bullets = old.boxes().into_iter().find_map(|id| {
            let blocks = self.core.doc.children(Container::Box(id))?;
            let mut lists = blocks.iter().filter_map(|b| self.core.doc.paragraph(*b));
            lists.find_map(|p| p.format.list)
        });
        let size = [old.width, old.height];
        let (new, mut ops) = self.diagram_group(list, size, bullets);
        let (drawn, _) = self.diagram_group(&was, size, bullets.or(Some(1)));
        let mut shape = Shape {
            name: new.name,
            description: new.description,
            group: new.group,
            ..old.clone()
        };
        if let (Some(old), Some(drawn), Some(new)) = (&old.group, &drawn.group, &mut shape.group) {
            for part in &mut new.parts {
                let Inline::Shape(s) = &mut part.object else {
                    continue;
                };
                let of = |g: &ShapeGroup| {
                    let mut shapes = g.parts.iter().filter_map(|p| match &p.object {
                        Inline::Shape(x) if x.name == s.name => Some(x.clone()),
                        _ => None,
                    });
                    shapes.next()
                };
                if let (Some(old), Some(drawn)) = (of(old), of(drawn)) {
                    keep_look(&old, &drawn, s);
                }
            }
        }
        for id in old.boxes() {
            let blocks = self.core.doc.children(Container::Box(id));
            let blocks = blocks.unwrap_or_default();
            ops.extend(blocks.first().map(|first| DocOp::DeleteBlocks {
                first: *first,
                count: blocks.len(),
            }));
        }
        let Ok(put) = self.core.doc.replace_object(at, Inline::Shape(shape)) else {
            return false;
        };
        ops.extend(put);
        if !typing {
            self.history.end_merge();
        }
        let key = typing.then_some(LIST);
        self.run("Diagram", key, Plan::new(ops, covering(at)))
            .is_ok()
    }
}
