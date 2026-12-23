//! Copy and paste on slides: what was copied here stays as it was, other
//! programs get text and pictures, and theirs become text, tables and
//! pictures of the slide.

use ed_html::{Block, Cell, Content, Kind, Line, LineKind, Table, Upright};
use ed_model::doc::{Align, CharFormat, Color, Emu, NumFormat, OBJECT, RichText};
use ed_model::slides::{
    Autofit, BodyProps, Bullet, CellLines, Fill, Outline, Shape, ShapeId, ShapeKind, SlideCell,
    SlideError, SlidePara, SlideParaFormat, SlideRow, SlideTable, TextAnchor, TextBody, Transform,
};
use ed_slides::TextClip;
use ed_ui::actions::{Copy, Cut, Paste, PasteOurs, PasteText, PasteTheirs};
use ed_ui::clipboard::{self, Copied};
use gpui::{ClipboardEntry, ClipboardItem, Context, Window};

use super::SlidesView;
use crate::canvas::{Area, Picture};
use crate::copied;
use crate::view::normalize_newlines;

const TWIP: Emu = 635;
/// Of a table that is pasted; larger ones become text.
const MOST_ROWS: usize = 75;
const MOST_COLUMNS: usize = 75;
/// Where the marks of a list hang, for each level.
const HANG: Emu = 342_900;
/// Around the shapes of a picture, in slide pixels: shadows and thick lines.
const AROUND: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// As PowerPoint does it: the fonts, sizes and colors of the slide.
    Ours,
    Theirs,
    Text,
}

/// What was copied on the slides last, with the number of the copy.
#[derive(Default)]
pub(super) struct Clips {
    text: Option<(u64, TextClip)>,
    /// These two with the number of the presentation too.
    shapes: Option<(u64, (u64, Vec<Shape>))>,
    slide: Option<(u64, (u64, ed_model::slides::SlideId))>,
}

fn of<T: Clone>(clip: &Option<(u64, T)>, number: Option<u64>) -> Option<T> {
    let clip = clip.as_ref().filter(|c| Some(c.0) == number)?;
    Some(clip.1.clone())
}

impl SlidesView {
    fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editing() {
            let Some(clip) = self.editor.copy_text() else {
                return false;
            };
            let html = copied::html(&content_of(&clip.paras), Kind::Text, None);
            let text = clip.text.replace('\n', "\r\n");
            let number = copied::put(Some(text), html, None, None, cx);
            self.clips.text = Some((number, clip));
            return true;
        }
        let shapes = match self.strip_active {
            true => Vec::new(),
            false => self.editor.copy_shapes(),
        };
        if shapes.is_empty() {
            return self.copy_slide(cx);
        }
        // Words in a frame that nobody sees are words for others too.
        let words = shapes.iter().map(|s| match &s.kind {
            ShapeKind::Auto(a) if a.text_box && is_bare(s) => a.text.as_ref(),
            _ => None,
        });
        let words: Option<Vec<&TextBody>> = words.collect();
        let picture = match words {
            None => self.shapes_picture(),
            Some(_) => None,
        };
        let mark = copied::mark();
        let number = match words.filter(|_| picture.is_none()) {
            Some(bodies) => {
                let paras = bodies.iter().flat_map(|b| b.paragraphs.clone());
                let html = copied::html(
                    &content_of(&paras.collect::<Vec<_>>()),
                    Kind::Text,
                    Some(&mark),
                );
                let text: Vec<String> = bodies.iter().map(|b| b.to_plain()).collect();
                let text = text.join("\n").replace('\n', "\r\n");
                copied::put(Some(text), html, None, None, cx)
            }
            None => {
                let name = || shapes.iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
                let text = picture.is_none().then(|| name().join("\r\n"));
                copied::put(text, None, picture, Some(&mark), cx)
            }
        };
        self.clips.shapes = Some((number, (self.pres_number, shapes)));
        let chosen = self.editor.selected_shapes().to_vec();
        self.leave(mark, chosen, cx);
        true
    }

    /// The slide itself, for others a picture of it.
    fn copy_slide(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.strip_active {
            return false;
        }
        let Some(slide) = self.editor.current_slide() else {
            return false;
        };
        let (w, h) = self.editor.slide_size();
        let index = self.editor.current();
        let Some(scene) = self.editor.scene(index) else {
            return false;
        };
        let white = ed_render::Color(0xFFFF_FFFF);
        let picture = self.picture(&scene.items, [0.0, 0.0, w, h], white);
        let mark = copied::mark();
        let number = copied::put(None, None, picture, Some(&mark), cx);
        self.clips.slide = Some((number, (self.pres_number, slide)));
        self.leave(mark, Vec::new(), cx);
        true
    }

    /// The selected shapes as they look on the slide, on nothing.
    fn shapes_picture(&mut self) -> Option<(Picture, f32)> {
        let scene = self.editor.scene(self.editor.current())?;
        let chosen = self.editor.selected_shapes();
        // One in a group is drawn by the group.
        let top = |id: &ShapeId| {
            let inner = scene.inner.iter().find(|b| b.id == *id);
            inner.and_then(|b| b.group).unwrap_or(*id)
        };
        let chosen: Vec<ShapeId> = chosen.iter().map(top).collect();
        let boxes = scene.shapes.iter().filter(|b| chosen.contains(&b.id));
        // As far as each reaches when it is turned.
        let reach = boxes.map(|b| {
            let f = b.frame;
            let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
            let (w, h) = match b.degrees {
                0.0 => (f.w / 2.0, f.h / 2.0),
                _ => (f.w.hypot(f.h) / 2.0, f.w.hypot(f.h) / 2.0),
            };
            [x - w, y - h, x + w, y + h]
        });
        let all = reach.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })?;
        let items = scene.parts.iter().filter(|p| chosen.contains(&p.0));
        let items = items.filter_map(|p| scene.items.get(p.1.clone())).flatten();
        let items: Vec<_> = items.cloned().collect();
        let [left, top, right, bottom] = all;
        let area = [left - AROUND, top - AROUND, right + AROUND, bottom + AROUND];
        self.picture(&items, area, ed_render::Color(0))
    }

    /// `area` is left, top, right and bottom in slide pixels. With how many
    /// pixels the picture has for each.
    fn picture(
        &mut self,
        items: &[ed_render::Item],
        area: [f32; 4],
        color: ed_render::Color,
    ) -> Option<(Picture, f32)> {
        let [left, top, right, bottom] = area;
        let (w, h) = ((right - left).max(1.0), (bottom - top).max(1.0));
        let scale = (8e6 / (w * h)).sqrt().min(2.0);
        let area = Area {
            left: (left * scale).floor() as i32,
            top: (top * scale).floor() as i32,
            width: (w * scale).ceil() as usize,
            height: (h * scale).ceil() as usize,
        };
        let media = Some(&self.editor.presentation().media);
        let with = (self.editor.shaper(), media);
        let picture = copied::drawn(&self.painter.drawn_on(items, scale, area, color, with))?;
        Some((picture, scale))
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }

    pub(super) fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        // Slides are moved in the strip, and not cut.
        if self.strip_active && !self.editing() || !self.copy_selection(cx) {
            return;
        }
        let r = if self.editing() {
            self.editor.delete_text_selection("Cut")
        } else {
            self.editor.delete_shapes()
        };
        self.report(r, w, cx);
    }

    pub(super) fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Ours, true, w, cx);
    }

    pub(super) fn paste_ours(&mut self, _: &PasteOurs, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Ours, false, w, cx);
    }

    pub(super) fn paste_theirs(&mut self, _: &PasteTheirs, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Theirs, true, w, cx);
    }

    pub(super) fn paste_text(&mut self, _: &PasteText, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Text, false, w, cx);
    }

    /// `as_it_was`: what was copied here comes back exactly.
    fn paste_as(&mut self, how: How, as_it_was: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(there) = clipboard::read_all(cx) else {
            return;
        };
        let number = clipboard::ours(&there);
        let here = of(&self.clips.slide, number).is_some_and(|s| s.0 == self.pres_number);
        let theirs = how == How::Theirs;
        if how != How::Text && !here && self.slide_from_file(&there, theirs, cx) {
            return;
        }
        let r = self.put_in(&there, how, as_it_was);
        self.report(r, w, cx);
    }

    fn put_in(&mut self, there: &Copied, how: How, as_it_was: bool) -> Result<(), SlideError> {
        let number = clipboard::ours(there);
        if how != How::Text {
            let shapes = of(&self.clips.shapes, number);
            if let Some((_, shapes)) = shapes.as_ref().filter(|s| s.0 == self.pres_number) {
                return self.editor.paste_shapes(shapes);
            }
            if self.shapes_from_file(there) {
                return Ok(());
            }
            if let Some((_, slide)) =
                of(&self.clips.slide, number).filter(|s| s.0 == self.pres_number)
                && let Some(index) = self.editor.presentation().slide_index(slide)
            {
                self.editor.go_to(index);
                return self.editor.duplicate_slide();
            }
        }
        let text = there.item.text().map(|t| normalize_newlines(&t));
        let text = text.unwrap_or_default();
        let clip = of(&self.clips.text, number).filter(|_| as_it_was);
        if self.editing() && clip.is_some() {
            return self.editor.paste_text(&text, clip.as_ref());
        }
        let theirs = how == How::Theirs;
        if how != How::Text {
            if copied::is_picture(there) {
                return self.paste_pictures(&there.item);
            }
            if let Some(content) = copied::content(there) {
                return match self.editing() {
                    true => self.paste_words(&content, theirs),
                    false => self.paste_content(content, theirs),
                };
            }
        }
        if text.is_empty() {
            return Ok(());
        }
        if self.editing() {
            return self.editor.paste_text(&text, None);
        }
        // Text pasted on the slide becomes a text box.
        let (sw, sh) = self.editor.slide_size();
        let rect = ed_render::Rect::new(sw * 0.25, sh * 0.4, sw * 0.5, 40.0);
        self.editor.paste_text_box(&text, rect)
    }

    fn paste_pictures(&mut self, item: &ClipboardItem) -> Result<(), SlideError> {
        for e in item.entries() {
            match e {
                ClipboardEntry::Image(i) => {
                    self.editor.insert_picture(i.bytes.clone(), "")?;
                }
                ClipboardEntry::ExternalPaths(files) => {
                    for file in files.paths().iter().take(100) {
                        let name = file.file_name().unwrap_or_default().to_string_lossy();
                        // Other files than pictures are left out.
                        let Ok(bytes) = std::fs::read(file) else {
                            continue;
                        };
                        if ed_editor::picture::picture_type(&bytes).is_some() {
                            self.editor.insert_picture(bytes, &name)?;
                        }
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
        Ok(())
    }

    /// Into the text that is written in; a table comes as lines.
    fn paste_words(&mut self, content: &Content, theirs: bool) -> Result<(), SlideError> {
        let mut paras = Vec::new();
        let mut text = String::new();
        for b in &content.blocks {
            let from = paras.len();
            match b {
                Block::Para(_) => {
                    paras.extend(slide_paras(content, std::slice::from_ref(b), theirs))
                }
                Block::Table(_) => {
                    let lone = Content {
                        blocks: vec![b.clone()],
                        ..Content::default()
                    };
                    paras.extend(lone.plain().split('\n').map(SlidePara::new));
                }
            }
            for p in &paras[from..] {
                if !text.is_empty() || from > 0 {
                    text.push('\n');
                }
                text.push_str(&p.text.text);
            }
        }
        if let [one] = &mut paras[..]
            && content.open
        {
            // A part of a line goes on in the line it lands in.
            one.format = SlideParaFormat::default();
        }
        let clip = TextClip { text, paras };
        let words = clip.text.clone();
        self.editor.paste_text(&words, Some(&clip))
    }

    /// On the slide: a box for the text, one shape for each table and picture.
    fn paste_content(&mut self, content: Content, theirs: bool) -> Result<(), SlideError> {
        let size = self.editor.presentation().size;
        let mut shapes = Vec::new();
        let mut words: Vec<Block> = Vec::new();
        let mut at = size.height / 5;
        let left = size.width / 6;
        let wide = size.width - 2 * left;
        let mut place = |shape: &mut Shape, height: Emu| {
            let width = shape.transform.map_or(wide, |t| t.width);
            let y = at.min((size.height - height).max(0));
            shape.transform = Some(Transform::new((size.width - width) / 2, y, width, height));
            at = y + height + size.height / 40;
        };
        let write = |words: &mut Vec<Block>| -> Option<(Shape, Emu)> {
            let paras = slide_paras(&content, &std::mem::take(words), theirs);
            if paras.iter().all(|p| p.text.text.trim().is_empty()) {
                return None;
            }
            let height = height_of(&paras, wide);
            let mut s = Shape::text_box(ShapeId(0), Transform::new(0, 0, wide, height), "");
            if let ShapeKind::Auto(a) = &mut s.kind {
                a.text = Some(TextBody {
                    props: BodyProps {
                        wrap: Some(true),
                        autofit: Some(Autofit::Resize),
                        ..BodyProps::default()
                    },
                    paragraphs: paras,
                    ..TextBody::default()
                });
            }
            Some((s, height))
        };
        for b in &content.blocks {
            match b {
                Block::Table(t) if t.rows.len() <= MOST_ROWS && t.columns.len() <= MOST_COLUMNS => {
                    if let Some((mut s, height)) = write(&mut words) {
                        place(&mut s, height);
                        shapes.push(s);
                    }
                    let table = slide_table(&content, t, wide, theirs);
                    if table.check().is_err() {
                        continue;
                    }
                    let height = table.rows.iter().map(|r| r.height).sum();
                    let width = table.columns.iter().sum();
                    let mut s = Shape::new(ShapeId(0), "Table", ShapeKind::Table(table));
                    s.transform = Some(Transform::new(0, 0, width, height));
                    place(&mut s, height);
                    shapes.push(s);
                }
                Block::Table(_) => {
                    let lone = Content {
                        blocks: vec![b.clone()],
                        ..Content::default()
                    };
                    words.extend(lone.plain().split('\n').map(|l| {
                        Block::Para(ed_html::Para {
                            text: ed_model::doc::Paragraph::new(l, Default::default()),
                            ..Default::default()
                        })
                    }));
                }
                Block::Para(_) => words.push(b.clone()),
            }
        }
        if let Some((mut s, height)) = write(&mut words) {
            place(&mut s, height);
            shapes.push(s);
        }
        // Pictures in the text stand on their own.
        let mut pictures = Vec::new();
        pictures_in(&content.blocks, &mut pictures);
        for i in pictures.into_iter().take(100) {
            let Some(m) = content.media.get(&i.media) else {
                continue;
            };
            let own = ed_editor::picture::natural_size(&m.bytes).unwrap_or((400, 300));
            let own = (Emu::from(own.0) * 9525, Emu::from(own.1) * 9525);
            let (w, h) = match (i.width, i.height) {
                (w, h) if w > 0 && h > 0 => (w, h),
                _ => (own.0.max(1), own.1.max(1)),
            };
            let fit = (size.width as f64 * 0.8 / w as f64).min(size.height as f64 * 0.8 / h as f64);
            let part = |v: Emu| ((v as f64 * fit.min(1.0)) as Emu).max(1);
            let media = self.editor.add_media(m.bytes.to_vec(), &i.description)?;
            let picture = ed_model::slides::Picture {
                media,
                crop: Default::default(),
                clip: None,
            };
            let mut s = Shape::new(ShapeId(0), "Picture", ShapeKind::Picture(picture));
            s.description = i.description.clone();
            s.transform = Some(Transform::new(0, 0, part(w), part(h)));
            place(&mut s, part(h));
            shapes.push(s);
        }
        self.editor.paste_shapes(&shapes)
    }
}

/// Without a frame or a color behind the text.
fn is_bare(s: &Shape) -> bool {
    let none = |f: &Option<Fill>| matches!(f, None | Some(Fill::None));
    none(&s.fill) && s.outline.as_ref().is_none_or(|o| none(&o.fill))
}

fn pictures_in(blocks: &[Block], out: &mut Vec<ed_model::doc::Image>) {
    for b in blocks {
        match b {
            Block::Para(p) => out.extend(p.text.text.objects.iter().filter_map(|o| match o {
                ed_model::doc::Inline::Image(i) => Some(i.clone()),
                _ => None,
            })),
            Block::Table(t) => {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    pictures_in(&c.blocks, out);
                }
            }
        }
    }
}

/// How high the paragraphs are about, until they are laid out.
fn height_of(paras: &[SlidePara], wide: Emu) -> Emu {
    let one = |p: &SlidePara| {
        let size = p.text.spans.iter().filter_map(|s| s.format.size).max();
        // Half points; a letter is half as wide as it is high.
        let size = f64::from(size.unwrap_or(36)) * 6350.0;
        let lines = p.text.text.chars().count() as f64 * size * 0.5 / wide.max(1) as f64;
        size * 1.2 * lines.ceil().max(1.0)
    };
    paras.iter().map(one).sum::<f64>() as Emu + 91_440
}

fn letters(f: &CharFormat, theirs: bool) -> CharFormat {
    let some = CharFormat {
        bold: f.bold,
        bold_cs: f.bold_cs,
        italic: f.italic,
        italic_cs: f.italic_cs,
        underline: f.underline.clone().filter(|_| f.link.is_none()),
        strike: f.strike,
        vertical: f.vertical,
        link: f.link.clone(),
        ..CharFormat::default()
    };
    if !theirs {
        return some;
    }
    CharFormat {
        font: f.font.clone(),
        font_cs: f.font_cs.clone(),
        size: f.size,
        size_cs: f.size_cs,
        color: f.color.clone().filter(|_| f.link.is_none()),
        ..some
    }
}

/// The name PowerPoint has for a way to count.
fn scheme(format: &NumFormat, text: &str) -> &'static str {
    let bracket = text.ends_with(')');
    match format {
        NumFormat::LowerLetter if bracket => "alphaLcParenR",
        NumFormat::LowerLetter => "alphaLcPeriod",
        NumFormat::UpperLetter if bracket => "alphaUcParenR",
        NumFormat::UpperLetter => "alphaUcPeriod",
        NumFormat::LowerRoman if bracket => "romanLcParenR",
        NumFormat::LowerRoman => "romanLcPeriod",
        NumFormat::UpperRoman if bracket => "romanUcParenR",
        NumFormat::UpperRoman => "romanUcPeriod",
        NumFormat::Devanagari if bracket => "hindiNumParenR",
        NumFormat::Devanagari => "hindiNumPeriod",
        _ if bracket => "arabicParenR",
        _ => "arabicPeriod",
    }
}

fn slide_paras(content: &Content, blocks: &[Block], theirs: bool) -> Vec<SlidePara> {
    let mut out = Vec::new();
    for b in blocks {
        let Block::Para(p) = b else { continue };
        let mut text = RichText::default();
        let mut at = 0;
        for s in &p.text.text.spans {
            let run = &p.text.text.text[at..at + s.len];
            at += s.len;
            let run: String = run.chars().filter(|c| *c != OBJECT).collect();
            text.push_str(&run, letters(&s.format, theirs));
        }
        // A line with nothing but a picture, which stands on its own.
        if text.is_empty() && !p.text.text.objects.is_empty() {
            continue;
        }
        let f = &p.text.format;
        let align = f.align.clone();
        let mut format = SlideParaFormat {
            align: align.filter(|a| theirs || matches!(a, Align::Center | Align::Right)),
            ..SlideParaFormat::default()
        };
        if let Some(item) = p.list {
            let level = content
                .lists
                .get(item.list)
                .and_then(|l| l.get(usize::from(item.level)));
            let deep = Emu::from(item.level.min(8)) + 1;
            format.margin_left = Some(HANG * deep);
            format.indent = Some(-HANG);
            format.bullet = Some(match level {
                Some(l) if !matches!(l.format, NumFormat::Bullet | NumFormat::None) => {
                    Bullet::AutoNumber {
                        scheme: scheme(&l.format, &l.text).into(),
                        start: l.start.max(1),
                    }
                }
                _ => Bullet::Char("•".into()),
            });
        }
        out.push(SlidePara {
            text,
            format,
            end: CharFormat::default(),
        });
    }
    out
}

fn outline(line: Line) -> Outline {
    Outline {
        // Eighths of a point.
        width: Some(Emu::from(line.width) * 12_700 / 8),
        fill: Some(Fill::Solid(Color::Rgb(line.color.unwrap_or(0)))),
        dash: match line.kind {
            LineKind::Dotted | LineKind::Hair => Some("sysDot".into()),
            LineKind::Dashed => Some("dash".into()),
            LineKind::DotDash => Some("dashDot".into()),
            LineKind::DotDotDash => Some("lgDashDotDot".into()),
            LineKind::Solid | LineKind::Double => None,
        },
        ..Outline::default()
    }
}

fn slide_table(content: &Content, t: &Table, wide: Emu, theirs: bool) -> SlideTable {
    let count = t.columns.len();
    let rest = wide / count.max(1) as Emu;
    let known = t
        .columns
        .iter()
        .map(|c| c.map_or(rest, |c| Emu::from(c) * TWIP));
    let mut columns: Vec<Emu> = known.map(|c| c.max(100_000)).collect();
    let sum: Emu = columns.iter().sum();
    // Narrow ones of a sheet look lost on a slide.
    if sum > wide || !theirs {
        for c in &mut columns {
            *c = (*c as f64 * wide as f64 / sum.max(1) as f64) as Emu;
        }
    }
    let blank = || SlideRow {
        height: 370_840,
        cells: vec![SlideCell::new(""); count],
    };
    let mut rows: Vec<SlideRow> = t.rows.iter().map(|_| blank()).collect();
    for (r, row) in t.rows.iter().enumerate() {
        if let Some(h) = row.height.filter(|_| theirs) {
            rows[r].height = (Emu::from(h) * TWIP).clamp(100_000, 5_000_000);
        }
        for c in &row.cells {
            let right = (c.column + c.columns.max(1)).min(count);
            let down = (r + c.rows.max(1)).min(rows.len());
            for (y, row) in rows.iter_mut().enumerate().take(down).skip(r) {
                for (x, cell) in row.cells.iter_mut().enumerate().take(right).skip(c.column) {
                    cell.h_merge = x > c.column;
                    cell.v_merge = y > r;
                }
            }
            let Some(first) = rows[r].cells.get_mut(c.column) else {
                continue;
            };
            *first = slide_cell(content, c, theirs);
            first.grid_span = (right - c.column) as u32;
            first.row_span = (down - r) as u32;
        }
    }
    let plain = "{5940675A-B579-460E-94D1-54222C63F5DA}";
    SlideTable {
        columns,
        rows,
        style: Some(match theirs {
            // No style, with a grid.
            true => plain.into(),
            false => "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}".into(),
        }),
        options: match theirs {
            true => Vec::new(),
            false => vec!["firstRow".into(), "bandRow".into()],
        },
    }
}

fn slide_cell(content: &Content, c: &Cell, theirs: bool) -> SlideCell {
    let mut cell = SlideCell::new("");
    let mut paras = slide_paras(content, &c.blocks, theirs);
    if paras.is_empty() {
        paras.push(SlidePara::default());
    }
    for p in &mut paras {
        // Numbers of a sheet stand at the right.
        let number = matches!(c.value, Some(ed_html::Value::Number(_)));
        let side = c.align.clone().or(number.then_some(Align::Right));
        p.format.align = p.format.align.take().or(side);
    }
    cell.text.paragraphs = paras;
    if !theirs {
        return cell;
    }
    cell.fill = c.fill.map(|f| Fill::Solid(Color::Rgb(f)));
    let [left, right, top, bottom] = c.lines;
    cell.lines = CellLines {
        left: left.map(outline),
        right: right.map(outline),
        top: top.map(outline),
        bottom: bottom.map(outline),
    };
    cell.text.props.anchor = match c.upright {
        Some(Upright::Middle) => Some(TextAnchor::Middle),
        Some(Upright::Bottom) => Some(TextAnchor::Bottom),
        _ => None,
    };
    cell
}

/// Text of a slide for other programs.
fn content_of(paras: &[SlidePara]) -> Content {
    let blocks = paras.iter().map(|p| {
        let mut text = p.text.clone();
        for s in &mut text.spans {
            s.format = CharFormat {
                highlight: s.format.highlight,
                ..letters(&s.format, true)
            };
            // Colors of the theme have no meaning elsewhere.
            s.format.color = s.format.color.take().filter(|c| matches!(c, Color::Rgb(_)));
        }
        let format = ed_model::doc::ParaFormat {
            align: p.format.align.clone(),
            ..Default::default()
        };
        Block::Para(ed_html::Para {
            text: ed_model::doc::Paragraph { text, format },
            ..Default::default()
        })
    });
    Content {
        blocks: blocks.collect(),
        open: true,
        ..Content::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> Content {
        ed_html::read(html, &mut |_| None)
    }

    #[test]
    fn text_takes_the_look_of_the_slide_or_keeps_its_own() {
        let c = page("<p><b style='font-size:30pt;color:red'>a</b>b</p><ol><li>c</ol>");
        for (theirs, size) in [(true, Some(60)), (false, None)] {
            let p = slide_paras(&c, &c.blocks, theirs);
            let first = &p[0].text.spans[0].format;
            assert_eq!((first.bold, first.size), (Some(true), size));
            assert_eq!(first.color.is_some(), theirs);
            let number = Bullet::AutoNumber {
                scheme: "arabicPeriod".into(),
                start: 1,
            };
            assert_eq!(p[1].format.bullet, Some(number));
            assert_eq!(p[1].format.indent, Some(-HANG));
        }
    }

    #[test]
    fn tables_keep_merged_cells() {
        let c =
            page("<table><tr><td rowspan=2>a<td colspan=2 bgcolor=yellow>b<tr><td>c<td>d</table>");
        let t = slide_table(&c, c.only_table().unwrap(), 9_000_000, true);
        t.check().unwrap();
        assert_eq!((t.rows.len(), t.columns.len()), (2, 3));
        let at = |r: usize, c: usize| &t.rows[r].cells[c];
        assert_eq!((at(0, 0).row_span, at(1, 0).v_merge), (2, true));
        assert_eq!((at(0, 1).grid_span, at(0, 2).h_merge), (2, true));
        assert_eq!(at(0, 1).fill, Some(Fill::Solid(Color::Rgb(0xFFFF00))));
        assert_eq!(at(1, 2).text.to_plain(), "d");
        let sum: Emu = t.columns.iter().sum();
        assert!(sum <= 9_000_000);
    }
}
