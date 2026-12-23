//! The outline: the titles and texts of all slides as one list that is
//! edited in place. Its caret is the editor's own, so typing, formats and
//! undo are those of the slide.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use ed_model::doc::CharFormat;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Bullet, LayoutId, LevelStyle, PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind,
    SlideError, SlideId, SlidePara, SlideParaFormat, SlideParaProp, TextBody, TextLoc, TextPos,
    Transform,
};
use ed_render::{Color, Item, Point, Rect};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::text::{Request, Source, TextBox, lay_out, paint};

/// Room for the number of the slide, left of its text.
pub const NUMBERS: f32 = 34.0;
const RIGHT: f32 = 10.0;
/// Above and below each slide's text.
const ROOM: f32 = 5.0;
/// Half-points.
const TITLE_SIZE: u32 = 21;
const TEXT_SIZE: u32 = 19;
/// How far each level goes in, in EMU.
const LEVEL: i64 = 152_400;
const INK: u32 = 0x262626;
const MUTED: Color = Color(0x8A8A8AFF);
const SELECTION: Color = Color(0x3C78D866);
const CARET: Color = Color(0x000000FF);

struct Entry {
    slide: SlideId,
    key: u64,
    top: f32,
    height: f32,
    /// The title first, then the other texts. Places are from the top of the
    /// entry.
    boxes: Vec<TextBox>,
}

/// The outline as laid out. Only slides that change are laid out again.
#[derive(Default)]
pub struct Outline {
    /// Only the titles are listed.
    pub titles_only: bool,
    width: f32,
    entries: Vec<Entry>,
    height: f32,
}

/// Where a press in the outline is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineHit {
    /// The number of this slide, or where it has no text.
    Slide(usize),
    Text(TextPos),
}

/// Moving the caret where the editor's own ways end: out of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineStep {
    Up,
    Down,
    /// To the end of the text before.
    Before,
    /// To the start of the text after.
    After,
}

fn is_title(s: &Shape) -> bool {
    let kind = s.placeholder.as_ref().map(|p| p.kind.master_kind());
    kind == Some(PlaceholderKind::Title)
}

fn has_text(s: &Shape) -> bool {
    let all = s.text().map(|t| t.paragraphs.iter());
    all.is_some_and(|mut p| p.any(|p| !p.text.is_empty()))
}

/// The texts of a slide that are in its outline: its title and what is in
/// places for text, but not text boxes, dates and numbers.
fn texts(pres: &Presentation, slide: SlideId) -> Vec<&Shape> {
    let Some(s) = pres.slide(slide) else {
        return Vec::new();
    };
    let body = |s: &&Shape| {
        let kind = s.placeholder.as_ref().map(|p| &p.kind);
        matches!(
            kind,
            Some(PlaceholderKind::Body | PlaceholderKind::Object | PlaceholderKind::Subtitle)
        ) && matches!(s.kind, ShapeKind::Auto(_))
            && s.text().is_some()
    };
    let title = s.shapes.iter().find(|s| is_title(s) && s.text().is_some());
    title
        .into_iter()
        .chain(s.shapes.iter().filter(body))
        .collect()
}

/// The text as the outline shows it: letters as bold and slanted as they
/// are, in the outline's own size, font and color.
fn plain(pres: &Presentation, loc: TextLoc, text: &TextBody, title: bool) -> TextBody {
    let bare = |f: &CharFormat| CharFormat {
        bold: f.bold,
        bold_cs: f.bold_cs,
        italic: f.italic,
        italic_cs: f.italic_cs,
        underline: f.underline.clone(),
        strike: f.strike,
        ..CharFormat::default()
    };
    let para = |p: &SlidePara| {
        let shown = pres.resolve_para(loc, &p.format);
        let mut out = p.clone();
        let bullet = shown.bullet.filter(|_| !title);
        out.format = SlideParaFormat {
            level: shown.level,
            // The sizes and pictures of bullets are not for the outline.
            bullet: bullet.map(|b| match b {
                Bullet::None => Bullet::None,
                Bullet::AutoNumber { scheme, start } => Bullet::AutoNumber { scheme, start },
                _ => Bullet::Char("•".into()),
            }),
            ..SlideParaFormat::default()
        };
        out.end = bare(&p.end);
        for s in &mut out.text.spans {
            s.format = bare(&s.format);
        }
        out
    };
    let mut out = TextBody {
        paragraphs: text.paragraphs.iter().map(para).collect(),
        ..TextBody::default()
    };
    for (i, level) in out.list_style.levels.iter_mut().enumerate() {
        let (size, left) = match title {
            true => (TITLE_SIZE, 0),
            false => (TEXT_SIZE, LEVEL * (i as i64 + 1)),
        };
        *level = Some(LevelStyle {
            para: SlideParaFormat {
                margin_left: Some(left),
                indent: Some(if title { 0 } else { -LEVEL }),
                ..SlideParaFormat::default()
            },
            chars: CharFormat {
                size: Some(size),
                size_cs: Some(size),
                bold: title.then_some(true),
                bold_cs: title.then_some(true),
                ..CharFormat::default()
            },
        });
    }
    out
}

impl Outline {
    pub fn height(&self) -> f32 {
        self.height
    }

    /// Top and bottom of a slide's text.
    pub fn place(&self, slide: usize) -> Option<(f32, f32)> {
        let e = self.entries.get(slide)?;
        Some((e.top, e.top + e.height))
    }

    /// The slides between two heights.
    pub fn seen(&self, from: f32, to: f32) -> Range<usize> {
        let first = self.entries.partition_point(|e| e.top + e.height <= from);
        let last = self.entries.partition_point(|e| e.top < to);
        first..last.max(first)
    }

    pub fn hit(&self, p: Point) -> Option<OutlineHit> {
        let i = self.entries.partition_point(|e| e.top <= p.y);
        let i = i.saturating_sub(1);
        let e = self.entries.get(i)?;
        if p.x < NUMBERS || p.y >= e.top + e.height && i + 1 == self.entries.len() {
            return Some(OutlineHit::Slide(i));
        }
        let q = Point::new(p.x, p.y - e.top);
        let n = e.boxes.partition_point(|b| b.frame.y <= q.y);
        let Some(b) = e.boxes.get(n.saturating_sub(1)) else {
            return Some(OutlineHit::Slide(i));
        };
        let (para, offset) = b.hit(q);
        let hit = b.loc.map(|loc| OutlineHit::Text(loc.at(para, offset)));
        hit.or(Some(OutlineHit::Slide(i)))
    }

    fn entry(&self, slide: SlideId) -> Option<(usize, &Entry)> {
        self.entries
            .iter()
            .enumerate()
            .find(|(_, e)| e.slide == slide)
    }

    /// The caret's box, from the top of the outline.
    pub fn caret(&self, at: TextPos) -> Option<Rect> {
        let (_, e) = self.entry(at.loc.slide)?;
        let b = e.boxes.iter().find(|b| b.loc == Some(at.loc))?;
        let r = b.caret(at.para, at.offset, false)?;
        Some(Rect::new(r.x, r.y + e.top, r.w, r.h))
    }

    /// Where the caret goes from `at`. `x` is where it aims.
    pub fn step(&self, at: TextPos, step: OutlineStep, x: f32) -> Option<TextPos> {
        let (i, e) = self.entry(at.loc.slide)?;
        let n = e.boxes.iter().position(|b| b.loc == Some(at.loc))?;
        let all = |i: usize| {
            let e = self.entries.get(i);
            e.into_iter().flat_map(|e| &e.boxes)
        };
        let before = || {
            let own = e.boxes[..n].iter().rev();
            let others = (0..i)
                .rev()
                .flat_map(|i| all(i).collect::<Vec<_>>().into_iter().rev());
            own.chain(others).next()
        };
        let after = || {
            let others = (i + 1..self.entries.len()).flat_map(all);
            e.boxes[n + 1..].iter().chain(others).next()
        };
        let line = |b: &TextBox, last: bool| -> Option<TextPos> {
            let p = if last {
                b.paras.last()
            } else {
                b.paras.first()
            }?;
            let lines = &p.layout.lines;
            let l = if last { lines.last() } else { lines.first() }?;
            let y = p.y + l.top + l.height / 2.0;
            let (para, offset) = b.hit(Point::new(x, y));
            Some(b.loc?.at(para, offset))
        };
        match step {
            OutlineStep::Before => {
                let b = before()?;
                let para = b.paras.len().checked_sub(1)?;
                Some(b.loc?.at(para, b.paras[para].text.len()))
            }
            OutlineStep::After => Some(after()?.loc?.at(0, 0)),
            OutlineStep::Up | OutlineStep::Down => {
                let up = step == OutlineStep::Up;
                let r = self.caret(at)?;
                let b = &e.boxes[n];
                let y = if up { r.y - 2.0 } else { r.y + r.h + 2.0 } - e.top;
                let first = b.paras.first()?;
                let last = b.paras.last()?;
                if up && y < first.y {
                    return line(before()?, true);
                }
                if !up && y >= last.y + last.height() {
                    return line(after()?, false);
                }
                let (para, offset) = b.hit(Point::new(x, y));
                Some(at.loc.at(para, offset))
            }
        }
    }
}

impl<S: Shaper> SlideEditor<S> {
    fn outline_key(&self, slide: SlideId, titles_only: bool) -> u64 {
        let pres = &self.deck.pres;
        let mut h = DefaultHasher::new();
        for s in texts(pres, slide) {
            s.id.hash(&mut h);
            if titles_only && !is_title(s) {
                continue;
            }
            if let Some(t) = s.text() {
                t.paragraphs.hash(&mut h);
                t.list_style.hash(&mut h);
            }
        }
        pres.slide(slide).map(|s| s.layout).hash(&mut h);
        pres.pages_revision().hash(&mut h);
        // An empty text is there while the caret is in it.
        let here = self.deck.view.text.map(|(a, _)| a.loc);
        here.filter(|l| l.slide == slide).hash(&mut h);
        titles_only.hash(&mut h);
        h.finish()
    }

    /// Lays out what changed since the last time.
    pub fn update_outline(&mut self, o: &mut Outline, width: f32) {
        if o.width != width {
            o.entries.clear();
            o.width = width;
        }
        let ids = self.deck.pres.slide_ids().to_vec();
        let mut old: std::collections::HashMap<SlideId, Entry> =
            o.entries.drain(..).map(|e| (e.slide, e)).collect();
        let mut top = ROOM;
        for id in ids {
            let key = self.outline_key(id, o.titles_only);
            let mut e = match old.remove(&id).filter(|e| e.key == key) {
                Some(e) => e,
                None => self.outline_entry(id, key, o),
            };
            e.top = top;
            top += e.height;
            o.entries.push(e);
        }
        o.height = top + ROOM;
    }

    fn outline_entry(&mut self, slide: SlideId, key: u64, o: &Outline) -> Entry {
        let here = self.deck.view.text.map(|(a, _)| a.loc);
        let mut boxes = Vec::new();
        let mut y = ROOM;
        let pres = &self.deck.pres;
        for s in texts(pres, slide) {
            let loc = TextLoc::shape(slide, s.id);
            let title = is_title(s);
            let shown = title || (!o.titles_only && (has_text(s) || here == Some(loc)));
            let (true, Some(text)) = (shown, s.text()) else {
                continue;
            };
            let mut stand_in = Shape::text_box(ShapeId(0), Transform::default(), "");
            if let ShapeKind::Auto(a) = &mut stand_in.kind {
                let text = plain(pres, loc, text, title);
                a.text = Some(text);
            }
            let Some(body) = stand_in.text() else {
                continue;
            };
            let request = Request {
                source: Source::Decoration {
                    slide,
                    master: None,
                    shape: &stand_in,
                },
                body,
                frame: Rect::new(
                    NUMBERS - 9.6,
                    y - 4.8,
                    (o.width - NUMBERS - RIGHT + 19.2).max(60.0),
                    0.0,
                ),
                number: 1,
                color: Some(INK),
                bold: false,
                italic: false,
                turn: None,
                scale: None,
            };
            let r = &mut self.renderer;
            let mut tb = lay_out(&r.shaper, &mut r.fonts, pres, &request);
            tb.loc = Some(loc);
            tb.frame.y = y;
            tb.frame.h = tb.height;
            y += tb.height;
            boxes.push(tb);
        }
        // A slide without any text still has its number.
        let height = y.max(ROOM + 16.0) + ROOM;
        Entry {
            slide,
            key,
            top: 0.0,
            height,
            boxes,
        }
    }

    /// Draws slide `index` of the outline with the top of the whole at
    /// `origin`.
    pub fn outline_items(
        &self,
        o: &Outline,
        index: usize,
        origin: Point,
        caret: bool,
    ) -> Vec<Item> {
        let Some(e) = o.entries.get(index) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        let shaper = &self.renderer.shaper;
        let untitled = |y: f32| Item::Glyphs {
            origin: Point::new(NUMBERS, y + 13.0),
            size: 13.0,
            color: MUTED,
            glyphs: shaper.shape("No title", 13.0).glyphs,
        };
        for b in &e.boxes {
            let here = self
                .deck
                .view
                .text
                .filter(|(a, _)| b.loc == Some(a.loc) && caret);
            if let Some((a, h)) = here {
                let (from, to) = match (a.para, a.offset) <= (h.para, h.offset) {
                    true => (a, h),
                    false => (h, a),
                };
                for p in from.para..=to.para {
                    let start = if p == from.para { from.offset } else { 0 };
                    let end = match p == to.para {
                        true => to.offset,
                        false => b.paras.get(p).map_or(0, |p| p.text.len()),
                    };
                    if from == to {
                        break;
                    }
                    let rects = b.span_rects(p, start, end, p != to.para);
                    items.extend(rects.into_iter().map(|rect| Item::Rect {
                        rect,
                        color: SELECTION,
                    }));
                }
                if let (true, Some(r)) = (from == to, b.caret(h.para, h.offset, false)) {
                    items.push(Item::Rect {
                        rect: Rect::new(r.x, r.y, 1.0, r.h),
                        color: CARET,
                    });
                }
            }
            paint(shaper, b, &mut items);
            let empty = b.paras.iter().all(|p| p.text.is_empty());
            if empty && here.is_none() {
                items.push(untitled(b.frame.y));
            }
        }
        if e.boxes.is_empty() {
            items.push(untitled(ROOM));
        }
        let to = ed_render::Scale {
            s: 1.0,
            dx: origin.x,
            dy: origin.y + e.top,
        };
        to.items(&items)
    }

    /// Puts the caret there and shows its slide; `extend` selects up to it
    /// when it is in the same text.
    pub fn outline_select(&mut self, at: TextPos, extend: bool) {
        let anchor = self.deck.view.text.map(|(a, _)| a);
        match anchor.filter(|a| extend && a.loc == at.loc) {
            Some(a) => {
                self.edit_text_at(at);
                self.deck.view.text = Some((a, at));
            }
            None => self.edit_text_at(at),
        }
    }

    fn outline_place(&self) -> Option<(TextPos, usize, bool)> {
        let (_, at) = self.deck.view.text?;
        let index = self.deck.pres.slide_index(at.loc.slide)?;
        let shape = self.deck.pres.shape(at.loc.slide, at.loc.shape)?;
        Some((at, index, is_title(shape)))
    }

    fn outline_body(&self, slide: SlideId) -> Option<(TextLoc, &TextBody)> {
        let mut all = texts(&self.deck.pres, slide).into_iter();
        let s = all.find(|s| !is_title(s))?;
        Some((TextLoc::shape(slide, s.id), s.text()?))
    }

    /// A slide after `index` with this title and text, laid out as the slide
    /// at `index` or, for a title slide, as the next layout with text.
    fn outline_slide(
        &mut self,
        index: usize,
        title: SlidePara,
        text: Vec<SlidePara>,
    ) -> Result<Option<(SlideOp, TextLoc)>, SlideError> {
        let pres = &mut self.deck.pres;
        let Some(slide) = pres.slide_ids().get(index).and_then(|s| pres.slide(*s)) else {
            return Ok(None);
        };
        let of_layout = |id, kind: PlaceholderKind| {
            let l = pres.layouts.get(&id);
            l.is_some_and(|l| {
                let mut kinds = l.shapes.iter().filter_map(|s| s.placeholder.as_ref());
                kinds.any(|p| p.kind == kind)
            })
        };
        let takes = |id| {
            of_layout(id, PlaceholderKind::Title)
                && (of_layout(id, PlaceholderKind::Object) || of_layout(id, PlaceholderKind::Body))
        };
        let mut layout = slide.layout;
        if !takes(layout) {
            let master = pres
                .layouts
                .get(&layout)
                .and_then(|l| pres.masters.get(&l.master));
            let all = || master.into_iter().flat_map(|m| m.layouts.iter().copied());
            // "Title and Content" before others that have more places.
            let plain = |l: &LayoutId| pres.layouts[l].kind.as_deref() == Some("obj");
            layout = all()
                .find(|l| plain(l) && takes(*l))
                .or_else(|| all().find(|l| takes(*l)))
                .unwrap_or(layout);
        }
        let mut op = pres.add_slide(layout, index + 1)?;
        let SlideOp::InsertSlide { id, slide, .. } = &mut op else {
            return Ok(None);
        };
        let mut place = None;
        let mut text = Some(text).filter(|t| !t.is_empty());
        for s in &mut slide.shapes {
            let (title_place, shape) = (is_title(s), s.id);
            let body = s
                .placeholder
                .as_ref()
                .is_some_and(|p| matches!(p.kind, PlaceholderKind::Object | PlaceholderKind::Body));
            let ShapeKind::Auto(a) = &mut s.kind else {
                continue;
            };
            if title_place && place.is_none() {
                a.text = Some(TextBody {
                    paragraphs: vec![title.clone()],
                    ..TextBody::default()
                });
                place = Some(TextLoc::shape(*id, shape));
            } else if body && let Some(paragraphs) = text.take() {
                a.text = Some(TextBody {
                    paragraphs,
                    ..TextBody::default()
                });
            }
        }
        // What has no place would be lost.
        Ok(place.filter(|_| text.is_none()).map(|place| (op, place)))
    }

    /// Enter in the outline: in a title it starts a new slide with what is
    /// behind the caret, else a paragraph.
    pub fn outline_enter(&mut self) -> Result<(), SlideError> {
        let Some((_, index, true)) = self.outline_place() else {
            return self.newline();
        };
        self.end_merge();
        let steps = self.history.steps();
        self.delete_text_selection("New slide")?;
        let Some((at, ..)) = self.outline_place() else {
            return Ok(());
        };
        let Some(old) = self.deck.pres.text(at.loc).cloned() else {
            return Ok(());
        };
        let mut head = old.clone();
        let mut tail = head
            .paragraphs
            .split_off(at.para.min(head.paragraphs.len() - 1));
        let rest = tail.remove(0);
        let mut first = rest.clone();
        first.text = rest.text.slice(0..at.offset);
        let behind = rest.text.slice(at.offset..rest.text.len());
        head.paragraphs.push(first);
        let mut title = SlidePara {
            text: behind,
            ..rest
        };
        for p in tail {
            title.text.append(p.text);
        }
        let Some((op, place)) = self.outline_slide(index, title, Vec::new())? else {
            return Ok(());
        };
        let mut ops = vec![op];
        if head != old {
            ops.push(SlideOp::SetText {
                loc: at.loc,
                body: Some(Box::new(head)),
            });
        }
        self.outline_edit("New slide", ops, place.at(0, 0))?;
        self.history.join_steps(steps, "New slide");
        Ok(())
    }

    fn outline_edit(
        &mut self,
        label: &str,
        ops: Vec<SlideOp>,
        at: TextPos,
    ) -> Result<(), SlideError> {
        self.end_merge();
        self.edit(label, None, ops, |_, _| View {
            slide: Some(at.loc.slide),
            shapes: vec![at.loc.shape],
            text: Some((at, at)),
            cells: None,
        })?;
        self.reset_typing();
        Ok(())
    }

    /// Tab in the outline: a level deeper. A title becomes the last point of
    /// the slide before, with its text below it.
    pub fn outline_deeper(&mut self) -> Result<(), SlideError> {
        let Some((at, index, title)) = self.outline_place() else {
            return Ok(());
        };
        if !title {
            return self.change_level(1);
        }
        let pres = &self.deck.pres;
        let slide = at.loc.slide;
        let before = index.checked_sub(1).map(|i| pres.slide_ids()[i]);
        let Some((to, body)) = before.and_then(|s| self.outline_body(s)) else {
            return Ok(());
        };
        // Only a slide that is all text can become text.
        let own = texts(pres, slide);
        let all = pres.slide(slide).map_or(0, |s| {
            let of = |s: &&Shape| {
                let footer = s.placeholder.as_ref().is_some_and(|p| p.kind.is_footer());
                !footer && !(s.placeholder.is_some() && s.text().is_some() && !has_text(s))
            };
            s.shapes.iter().filter(of).count()
        });
        if own.iter().filter(|s| has_text(s)).count() < all {
            return Ok(());
        }
        let mut new = body.clone();
        if new.paragraphs.iter().all(|p| p.text.is_empty()) {
            new.paragraphs.clear();
        }
        let start = new.paragraphs.len();
        for s in own {
            let title = is_title(s);
            for p in s.text().into_iter().flat_map(|t| &t.paragraphs) {
                if p.text.is_empty() && !title {
                    continue;
                }
                let level = pres
                    .resolve_para(TextLoc::shape(slide, s.id), &p.format)
                    .level;
                let level = if title {
                    0
                } else {
                    (level.unwrap_or(0) + 1).min(8)
                };
                let mut p = p.clone();
                p.format = SlideParaFormat {
                    level: Some(level).filter(|l| *l > 0),
                    ..SlideParaFormat::default()
                };
                new.paragraphs.push(p);
            }
        }
        let ops = vec![
            SlideOp::SetText {
                loc: to,
                body: Some(Box::new(new)),
            },
            SlideOp::DeleteSlide { id: slide },
        ];
        self.outline_edit("Increase level", ops, to.at(start + at.para, at.offset))
    }

    /// Shift+Tab in the outline: a level up. A point of the first level
    /// becomes the title of a new slide, with what is below it as text.
    pub fn outline_higher(&mut self) -> Result<(), SlideError> {
        let Some((at, index, title)) = self.outline_place() else {
            return Ok(());
        };
        let level = |p: usize| {
            let f = self.deck.pres.para_format(at.loc, p);
            f.map_or(0, |f| f.level)
        };
        if title || level(at.para) > 0 {
            return if title { Ok(()) } else { self.change_level(-1) };
        }
        let Some(old) = self.deck.pres.text(at.loc) else {
            return Ok(());
        };
        let mut head = old.clone();
        let count = head.paragraphs.len();
        let levels: Vec<u8> = (0..count).map(level).collect();
        let mut tail = head.paragraphs.split_off(at.para.min(count - 1));
        let mut new_title = tail.remove(0);
        new_title.format = SlideParaFormat::default();
        let mut below = true;
        for (p, level) in tail.iter_mut().zip(&levels[at.para + 1..]) {
            below &= *level > 0;
            if below {
                let up = level - 1;
                p.format
                    .apply(&SlideParaProp::Level(Some(up).filter(|l| *l > 0)));
            }
        }
        if head.paragraphs.is_empty() {
            head.paragraphs = TextBody::default().paragraphs;
        }
        let Some((op, place)) = self.outline_slide(index, new_title, tail)? else {
            return Ok(());
        };
        let ops = vec![
            op,
            SlideOp::SetText {
                loc: at.loc,
                body: Some(Box::new(head)),
            },
        ];
        self.outline_edit("Decrease level", ops, place.at(0, at.offset))
    }

    /// Ctrl+Enter in the outline: from the title to the text of the slide,
    /// else to a new slide.
    pub fn outline_next(&mut self) -> Result<(), SlideError> {
        let Some((at, index, title)) = self.outline_place() else {
            return Ok(());
        };
        if let (true, Some((loc, _))) = (title, self.outline_body(at.loc.slide)) {
            self.edit_text_at(loc.at(0, 0));
            return Ok(());
        }
        let new = SlidePara::default();
        match self.outline_slide(index, new, Vec::new())? {
            Some((op, place)) => self.outline_edit("New slide", vec![op], place.at(0, 0)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod tests;
