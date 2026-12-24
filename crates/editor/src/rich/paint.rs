//! The display list of what is visible: pages, text, selection, caret.
//! x is from the page's left edge, y from the viewport's top.

use std::ops::Range;

use ed_model::doc::{Block, BlockId, CommentInfo, Container, HeaderKind, Pos, TabLeader};
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::Shaper;

use super::core::{Core, Geom, OPAQUE_HEIGHT};
use super::objects_paint::{Depth, Drawn};
use super::proposals::PROPOSED;
use super::runs::{Changed, ObjectKind};
use super::underline::UnderlineLook;
use super::view_kinds::PageView;
use super::word_marks::wave;

pub(crate) const SELECTION: Color = Color(0xB4D5FEFF);
const SELECTION_ON_DARK: Color = Color(0x5B84B8FF);
/// Behind every match of a search.
pub(crate) const FOUND: Color = Color(0xFFE38AFF);
pub(super) const CURSOR: Color = Color(0x000000FF);
const GRID: Color = Color(0xD5DEEAFF);
const PAGE_EDGE: Color = Color(0xC8C8C8FF);
const OPAQUE_FILL: Color = Color(0xE4E4E4FF);
const OPAQUE_TEXT: Color = Color(0x555555FF);

pub(crate) const SEPARATOR: Color = Color(0x000000FF);
const HEADER_EDGE: Color = Color(0x4A6FA5FF);
const HEADER_LABEL: Color = Color(0xE8EFF8FF);

/// Half way to the white of the paper, for text that is not being edited.
pub(crate) fn fade(items: &mut [Item]) {
    for item in items {
        if let Item::Glyphs { color, .. } | Item::Line { color, .. } = item {
            let c = color.0 >> 8;
            color.0 = ((((c >> 1) & 0x7F7F7F) + 0x808080) << 8) | 0xFF;
        }
    }
}

/// Behind commented text, and where the caret is in it.
const COMMENTED: Color = Color(0xFFF1CCFF);
/// The ground of the fields of a mail merge.
const MERGED: Color = Color(0xD9D9D9FF);
const COMMENT_ACTIVE: Color = Color(0xFFD98AFF);
/// Beside lines with tracked changes.
const CHANGE_BAR: Color = Color(0x8A8A8AFF);

/// A position's place in reading order.
pub(crate) type Key = (usize, usize, usize);

fn rgb(c: u32) -> Color {
    Color((c << 8) | 0xFF)
}

/// Lines half a centimetre apart, to line things up with.
fn grid(area: Rect, out: &mut Vec<Item>) {
    const STEP: f32 = 96.0 / 2.54 / 2.0;
    let mut line = |from: (f32, f32), to: (f32, f32)| {
        out.push(Item::Line {
            from: Point::new(from.0, from.1),
            to: Point::new(to.0, to.1),
            width: 0.5,
            color: GRID,
        });
    };
    let (right, bottom) = (area.x + area.w, area.y + area.h);
    // The paper of a file can be of any size.
    let count = |length: f32| ((length / STEP) as usize).min(400);
    for i in 0..=count(area.w) {
        let x = area.x + i as f32 * STEP;
        line((x, area.y), (x, bottom));
    }
    for i in 0..=count(area.h) {
        let y = area.y + i as f32 * STEP;
        line((area.x, y), (right, y));
    }
}

#[derive(Default)]
pub(crate) struct Layers {
    pub back: Vec<Item>,
    /// Lines of tables, over the shading of every cell.
    pub lines: Vec<Item>,
    pub select: Vec<Item>,
    pub text: Vec<Item>,
    pub(super) front: Vec<Item>,
    /// Objects that are drawn at the end: then they are in these two.
    pub objects: Vec<Drawn>,
    pub behind: Vec<Item>,
    pub over: Vec<Item>,
}

impl Layers {
    pub fn append(&mut self, over: Layers) {
        self.back.extend(over.back);
        self.lines.extend(over.lines);
        self.select.extend(over.select);
        self.text.extend(over.text);
        self.front.extend(over.front);
        self.objects.extend(over.objects);
    }

    /// All of it, the lowest first.
    pub fn into_items(self) -> Vec<Item> {
        let mut items = self.behind;
        items.extend(self.back);
        items.extend(self.lines);
        items.extend(self.select);
        items.extend(self.text);
        items.extend(self.over);
        items.extend(self.front);
        items
    }
}

impl<S: Shaper> Core<S> {
    pub(crate) fn display_list(&mut self) -> DisplayList {
        self.with_shown_theme(Self::paint_view)
    }

    fn paint_view(&mut self) -> DisplayList {
        self.settle();
        self.refresh_comments();
        if !self.printing && !self.view.further {
            self.word_marks.begin();
        }
        let top = self.view_top();
        let vh = self.view_height as f64;
        let mut out = Layers::default();
        let mut paper = Vec::new();
        let total = self.pages_total();
        let pages: Vec<usize> = (self.page_of(top)..total)
            .take_while(|p| self.page_top(*p) < top + vh)
            .collect();
        if !self.on_paper() {
            paper.push(Item::Rect {
                rect: Rect::new(0.0, 0.0, self.page_width(), self.view_height),
                color: self.paper_color(),
            });
        }
        let sheets: &[usize] = if self.on_paper() { &pages } else { &[] };
        for &p in sheets {
            let sheet = self.page_sheet(p);
            let y = (self.page_top(p) - top) as f32;
            let paper_rect = Rect::new(sheet.x, y, sheet.width, sheet.pages.height as f32);
            let edge = Rect::new(
                paper_rect.x - 1.0,
                y - 1.0,
                paper_rect.w + 2.0,
                paper_rect.h + 2.0,
            );
            if !self.printing {
                paper.push(Item::Rect {
                    rect: edge,
                    color: PAGE_EDGE,
                });
                paper.push(Item::Rect {
                    rect: paper_rect,
                    color: self.paper_color(),
                });
                if self.grid {
                    let text = Rect::new(
                        sheet.left,
                        (sheet.pages.text_top(p) - top) as f32,
                        sheet.column,
                        (sheet.pages.text_bottom(p) - sheet.pages.text_top(p)) as f32,
                    );
                    grid(text, &mut paper);
                }
            }
            self.paint_watermark(p, paper_rect, &mut paper);
            self.paint_page_borders(p, paper_rect, &mut paper);
        }
        let editing = self.editing;
        let start = self.scroll_item;
        if self.columned {
            self.paint_columns(top, &mut out);
        } else {
            self.in_body(|c| {
                c.paint_flow(start, top, editing.is_none(), &mut out);
                c.paint_line_numbers(top, &mut out);
                pages
                    .iter()
                    .for_each(|p| c.collect_floats(*p, top, &mut out));
            });
            if self.fades() {
                fade(&mut out.text);
                out.objects.iter_mut().for_each(|o| o.faded = true);
            }
            self.paint_notes(&pages, top, &mut out);
        }
        for &p in &pages {
            for kind in [HeaderKind::Header, HeaderKind::Footer] {
                let mut layers = Layers::default();
                if editing
                    .is_some_and(|e| e.page == p && e.header().is_some_and(|h| h.kind == kind))
                {
                    self.paint_flow(0, top, true, &mut layers);
                    self.collect_floats(p, top, &mut layers);
                    if !self.printing {
                        self.paint_header_edge(p, kind, top, &mut layers);
                    }
                } else if let Some(place) = self.header_at(p, kind) {
                    self.in_header(place, p, |c| {
                        c.paint_flow(0, top, false, &mut layers);
                        c.collect_floats(p, top, &mut layers);
                    });
                    if !self.fades() && !self.printing {
                        fade(&mut layers.text);
                        layers.objects.iter_mut().for_each(|o| o.faded = true);
                    }
                    // Under the text of the page, whatever they say.
                    for o in &mut layers.objects {
                        o.depth = Depth::Behind;
                    }
                }
                out.append(layers);
            }
        }
        if let Some(x) = self.guide {
            out.front.push(Item::Line {
                from: Point { x, y: 0.0 },
                to: Point {
                    x,
                    y: self.view_height,
                },
                width: 1.0,
                color: HEADER_EDGE,
            });
        }
        self.paint_objects(top, &mut out);
        self.paint_drop(top, &mut out);
        paper.extend(out.into_items());
        DisplayList { items: paper }
    }

    /// The line between the header or footer being edited and the text.
    fn paint_header_edge(&self, page: usize, kind: HeaderKind, view_top: f64, out: &mut Layers) {
        let sheet = self.page_sheet(page);
        let y = match kind {
            HeaderKind::Header => sheet.pages.text_top(page),
            HeaderKind::Footer => sheet.pages.text_bottom(page),
        };
        let y = (y - view_top) as f32;
        out.back.push(Item::Line {
            from: Point { x: sheet.x, y },
            to: Point {
                x: sheet.x + sheet.width,
                y,
            },
            width: 1.0,
            color: HEADER_EDGE,
        });
        let y = match kind {
            HeaderKind::Header => y + 13.0,
            HeaderKind::Footer => y - 5.0,
        };
        let label = self.shaper.shape(&self.header_label(page, kind), 11.0);
        // The text of the page may go on under it.
        out.text.push(Item::Rect {
            rect: Rect {
                x: sheet.x + 4.0,
                y: y - 12.0,
                w: label.width + 8.0,
                h: 16.0,
            },
            color: HEADER_LABEL,
        });
        out.text.push(Item::Glyphs {
            origin: Point {
                x: sheet.x + 8.0,
                y,
            },
            size: 11.0,
            color: HEADER_EDGE,
            glyphs: label.glyphs,
        });
    }

    /// Fills a tab from `x0` to `x1`.
    fn paint_leader(
        &self,
        leader: TabLeader,
        (x0, x1): (f32, f32),
        baseline: f32,
        size: f32,
        color: Color,
        out: &mut Layers,
    ) {
        let thin = (size / 14.0).max(1.0);
        let mut rect = |x: f32, y: f32, w: f32, h: f32| {
            let rect = Rect { x, y, w, h };
            out.text.push(Item::Rect { rect, color });
        };
        // The dots of lines under each other are under each other.
        let (step, wide, y) = match leader {
            TabLeader::None => return,
            TabLeader::Underscore => return rect(x0, baseline + thin, x1 - x0, thin),
            TabLeader::Heavy => return rect(x0, baseline + thin, x1 - x0, 2.0 * thin),
            TabLeader::Dot => (size * 0.25, thin, baseline - thin),
            TabLeader::MiddleDot => (size * 0.25, thin, baseline - size * 0.3),
            TabLeader::Hyphen => (size * 0.33, size * 0.2, baseline - size * 0.25),
        };
        let mut n = (x0 / step).ceil() + 1.0;
        while (n + 1.0) * step < x1 {
            rect(n * step, y, wide, thin);
            n += 1.0;
        }
    }

    /// Paints the visible part of the flow in the fields from item `i` on;
    /// `active` is whether the selection is in it.
    pub(crate) fn paint_flow(&mut self, mut i: usize, top: f64, active: bool, out: &mut Layers) {
        let (_, bottom) = self.seen(top);
        i = self.before_caps(i);
        let sel = self.ordered();
        // A selected object has a frame instead.
        let shows = active && !self.printing && sel.0 != sel.1 && self.chosen_object().is_none();
        let sel = shows.then_some(sel);
        let sel_keys = sel.map(|(a, b)| (self.key(a), self.key(b)));
        while i < self.items.len() && self.item_top(i) < bottom {
            self.ensure_item(i);
            let item_top = self.item_top(i);
            let sheet = self.sheet(i);
            let id = self.items[i].id;
            match self.doc.block(id) {
                Some(Block::Paragraph(_)) => {
                    let x = sheet.left + self.cap_shift(id);
                    self.paint_para(id, x, item_top, top, sel, sel_keys, active, out);
                    if self.in_outline() && self.story == Container::Body {
                        self.paint_outline_mark(i, (item_top - top) as f32, out);
                    }
                }
                Some(Block::Table(_)) => self.paint_table(i, top, sel, active, out),
                _ => {
                    if let Some(Geom::Opaque { label, top: t }) = &self.items[i].geom {
                        let y = (item_top + *t as f64 - top) as f32;
                        let r = Rect {
                            x: sheet.left,
                            y,
                            w: sheet.column,
                            h: OPAQUE_HEIGHT,
                        };
                        out.back.push(Item::Rect {
                            rect: r,
                            color: OPAQUE_FILL,
                        });
                        if !label.glyphs.is_empty() {
                            out.text.push(Item::Glyphs {
                                origin: Point {
                                    x: r.x + 8.0,
                                    y: r.y + OPAQUE_HEIGHT * 0.5 + 4.0,
                                },
                                size: 12.0,
                                color: OPAQUE_TEXT,
                                glyphs: label.glyphs.clone(),
                            });
                        }
                    }
                }
            }
            i = self.shown_from(i + 1);
        }
    }

    pub(crate) fn paint_box(&self, r: Rect, label: &str, out: &mut Layers) {
        out.back.push(Item::Rect {
            rect: r,
            color: OPAQUE_FILL,
        });
        let shaped = self.shaper.shape(label, 11.0);
        if !shaped.glyphs.is_empty() {
            out.text.push(Item::Glyphs {
                origin: Point {
                    x: r.x + 4.0,
                    y: r.y + r.h * 0.5 + 4.0,
                },
                size: 11.0,
                color: OPAQUE_TEXT,
                glyphs: shaped.glyphs,
            });
        }
    }

    /// The part of paragraph `id` the selection covers, and whether it
    /// goes on past the paragraph's end.
    fn selected_in(
        &self,
        id: BlockId,
        len: usize,
        sel: Option<(Pos, Pos)>,
        keys: Option<(Key, Key)>,
    ) -> Option<(Range<usize>, bool)> {
        let (a, b) = sel?;
        let (ka, kb) = keys?;
        let k0 = self.key(Pos::new(id, 0));
        let start = if a.block == id {
            a.offset
        } else if (k0.0, k0.1) > (ka.0, ka.1) {
            0
        } else {
            return None;
        };
        let (end, past) = if b.block == id {
            (b.offset, false)
        } else if (k0.0, k0.1) < (kb.0, kb.1) {
            (len, true)
        } else {
            return None;
        };
        Some((start..end, past))
    }

    /// The sign for a paragraph's end that was inserted or deleted.
    fn paint_mark(&self, x: f32, y: f32, size: f32, color: u32, deleted: bool, out: &mut Layers) {
        let shaped = self.shaper.shape("\u{B6}", size);
        let up = if deleted { size * 0.27 } else { -size * 0.12 };
        out.text.push(Item::Line {
            from: Point { x, y: y - up },
            to: Point {
                x: x + shaped.width,
                y: y - up,
            },
            width: (size / 18.0).max(1.0),
            color: rgb(color),
        });
        out.text.push(Item::Glyphs {
            origin: Point { x, y },
            size,
            color: rgb(color),
            glyphs: shaped.glyphs,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_para(
        &mut self,
        id: BlockId,
        ox: f32,
        oy: f64,
        view_top: f64,
        sel: Option<(Pos, Pos)>,
        keys: Option<(Key, Key)>,
        active: bool,
        out: &mut Layers,
    ) {
        let (seen, bottom) = self.seen(view_top);
        let text = self.para_text(id).to_string();
        let selected = self.selected_in(id, text.len(), sel, keys);
        let head = self.sel.head;
        let here = active && !self.printing && self.show_cursor && head.block == id;
        let here = here && self.open_equation().is_none();
        let caret =
            (here && sel.is_none() && self.chosen_object().is_none()).then_some(head.offset);
        let composition = self
            .composition
            .as_ref()
            .filter(|(b, _)| active && *b == id)
            .map(|(_, r)| r.clone());
        let upstream = self.upstream;
        // They are about the text as it is now.
        let original = self.markup.show == super::review::ShowChanges::Original;
        let words = match self.printing || original {
            true => Vec::new(),
            false => self.word_marks.of(id, &text, active.then_some(head)),
        };
        let Some(l) = self.layouts.get(&id).filter(|l| !l.unseen) else {
            return;
        };
        let found = self
            .find
            .as_ref()
            .filter(|_| active && !self.printing && !self.marked.contains(&id))
            .and_then(|f| f.hits.get(&id))
            .map_or(&[][..], Vec::as_slice);
        let spoken = self.spoken.as_ref().filter(|s| s.0 == id && !self.printing);
        let found = found.iter().chain(spoken.map(|s| &s.1));
        let merged = self.merge_ranges(id);
        let with_comments = !self.printing && self.markup.comments;
        let comments = self.comments.marks.get(&id).filter(|_| with_comments);
        let comments = comments.map_or(&[][..], Vec::as_slice);
        let current = (!comments.is_empty() && active).then(|| self.comment_at(head));
        self.paint_frame(id, l, (ox, oy), view_top, out);
        let format = self.doc.paragraph(id).map(|p| &p.format);
        let mark = format.and_then(|f| self.markup.mark(f));
        let reshaped = format.is_some_and(|f| self.markup.reshaped(f));
        let caret_line = caret.map(|c| l.line_index(c, upstream));
        // White text, on a dark colour.
        let dark = l.ink.is_some();
        for (k, line) in l.lines.iter().enumerate() {
            let line_top = oy + line.top as f64;
            if line_top > bottom || line_top + (line.height as f64) < seen {
                continue;
            }
            let y = (line_top - view_top) as f32;
            let baseline = y + line.baseline;
            let x = |off: usize| ox + l.line_x(&text, k, off);
            let row = |x0: f32, x1: f32| Rect {
                x: x0,
                y,
                w: x1 - x0,
                h: line.height,
            };
            let last = k + 1 == l.lines.len();
            for r in &merged {
                let (a, b) = (r.start.max(line.start), r.end.min(line.end));
                if a < b {
                    out.back.push(Item::Rect {
                        rect: row(x(a), x(b)),
                        color: MERGED,
                    });
                }
            }
            for (r, c) in comments {
                let (a, b) = (r.start.max(line.start), r.end.min(line.end));
                let empty = r.is_empty() && l.line_index(r.start, false) == k;
                let shows =
                    |c: CommentInfo| !c.resolved && !self.markup.without.contains(&c.author);
                if (a < b || empty) && self.doc.comment(*c).is_some_and(shows) {
                    let x0 = x(a);
                    let color = match current == Some(Some(*c)) {
                        true => COMMENT_ACTIVE,
                        false => COMMENTED,
                    };
                    out.back.push(Item::Rect {
                        rect: row(x0, x(b).max(x0 + 3.0)),
                        color,
                    });
                }
            }
            let mut changed = reshaped || (last && mark.is_some());
            let mut bar = CHANGE_BAR;
            let own = format.is_some_and(|f| self.markup.is_proposed(f));
            if own && (reshaped || last) {
                bar = rgb(PROPOSED);
            }
            if last && let Some((color, deleted)) = mark {
                self.paint_mark(x(line.end), baseline, l.mark_size(), color, deleted, out);
            }
            for &(at, leader) in &l.leaders {
                if line.start <= at && at < line.end {
                    let run = l.shaped.runs.iter().find(|r| r.text.contains(&at));
                    let paint = run.and_then(|r| l.paints.get(r.style));
                    let color = rgb(paint.map_or(0, |p| p.color));
                    let size = run.map_or(l.mark_size(), |r| r.size);
                    self.paint_leader(leader, (x(at), x(at + 1)), baseline, size, color, out);
                }
            }
            // Highlight, decorations and objects, run by run.
            for r in &l.shaped.runs {
                let (a, b) = (r.text.start.max(line.start), r.text.end.min(line.end));
                if a >= b {
                    continue;
                }
                let Some(paint) = l.paints.get(r.style) else {
                    continue;
                };
                changed |= paint.changed.is_some();
                if paint.changed.is_some_and(Changed::is_proposed) {
                    bar = rgb(PROPOSED);
                }
                if let Some(h) = paint.highlight {
                    out.back.push(Item::Rect {
                        rect: row(x(a), x(b)),
                        color: rgb(h),
                    });
                }
                let author = paint.changed.and_then(Changed::color);
                let inserted = matches!(paint.changed, Some(Changed::Inserted(_)));
                let deleted = matches!(paint.changed, Some(Changed::Deleted(_)));
                let underline = paint.underline || inserted;
                let strike = paint.strike || deleted;
                if let Some(object) = &paint.object {
                    let (x0, x1) = (x(a), x(b));
                    let rect = Rect {
                        x: x0,
                        y: baseline - r.ascent,
                        w: x1 - x0,
                        h: r.ascent + r.descent,
                    };
                    match object {
                        ObjectKind::Image(key) => out.text.push(Item::Image {
                            rect,
                            media: key.clone(),
                        }),
                        ObjectKind::Marker => {}
                        ObjectKind::Equation(shown) => {
                            let at = Pos::new(id, r.text.start);
                            let look = (r.size, author.unwrap_or(paint.color));
                            let origin = Point::new(x0, baseline - paint.raise);
                            self.paint_equation(shown, at, origin, look, active, out);
                        }
                        ObjectKind::Drawing => {
                            let at = Pos::new(id, r.text.start);
                            out.objects.extend(self.drawn_in_line(at, rect, view_top));
                        }
                        ObjectKind::Text(shaped) => out.text.push(Item::Glyphs {
                            origin: Point {
                                x: x0,
                                y: baseline - paint.raise,
                            },
                            size: r.size,
                            color: rgb(author.unwrap_or(paint.color)),
                            glyphs: shaped.glyphs.clone(),
                        }),
                        ObjectKind::Opaque(label) => {
                            out.back.push(Item::Rect {
                                rect,
                                color: OPAQUE_FILL,
                            });
                            let size = r.size * 0.85;
                            let shaped = self.shaper.shape(label, size);
                            out.text.push(Item::Glyphs {
                                origin: Point {
                                    x: x0 + 4.0,
                                    y: baseline,
                                },
                                size,
                                color: OPAQUE_TEXT,
                                glyphs: shaped.glyphs,
                            });
                        }
                    }
                }
                if underline || strike || paint.double_strike {
                    let visible = if b == line.end {
                        a + text[a..b].trim_end().len()
                    } else {
                        b
                    };
                    if visible > a {
                        let (x0, x1) = (x(a), x(visible));
                        let w = (r.size / 18.0).max(1.0);
                        let color = rgb(author.unwrap_or(paint.color));
                        let base = baseline - paint.raise;
                        let uy = (base + (r.size * 0.12).max(1.5)).round() + 0.5;
                        if underline {
                            let look = paint.underline_look;
                            let mut under = |a: usize, b: usize| {
                                out.text.extend(look.draw((x(a), x(b)), uy, w, color));
                            };
                            if look == UnderlineLook::Words {
                                for word in text[a..visible].split_whitespace() {
                                    let at = word.as_ptr() as usize - text.as_ptr() as usize;
                                    under(at, at + word.len());
                                }
                            } else {
                                under(a, visible);
                            }
                        }
                        let mut line_at = |yy: f32| {
                            out.text.push(Item::Line {
                                from: Point { x: x0, y: yy },
                                to: Point { x: x1, y: yy },
                                width: w,
                                color,
                            });
                        };
                        if strike {
                            line_at(base - r.size * 0.27);
                        }
                        if paint.double_strike {
                            line_at(base - r.size * 0.22);
                            line_at(base - r.size * 0.32);
                        }
                    }
                }
            }
            for m in &words {
                let (a, b) = (m.range.start.max(line.start), m.range.end.min(line.end));
                if a < b {
                    let y = baseline + (line.natural * 0.1).max(2.5);
                    out.text.push(wave(x(a), x(b), y, m.grammar));
                }
            }
            if (self.symbols || self.view.kind == PageView::Draft) && !self.printing {
                self.paint_symbols(
                    (&text, line),
                    x,
                    baseline,
                    (l.mark_size(), ox + line.room.1),
                    last && mark.is_none(),
                    out,
                );
            }
            for h in found.clone() {
                let (a, b) = (h.start.max(line.start), h.end.min(line.end));
                if a < b {
                    out.back.push(Item::Rect {
                        rect: row(x(a), x(b)),
                        color: FOUND,
                    });
                }
            }
            if let Some((range, past)) = &selected {
                let (a, b) = (range.start.max(line.start), range.end.min(line.end));
                let newline = last && *past;
                if a < b || newline {
                    let extra = if newline { 5.0 } else { 0.0 };
                    let (x0, x1) = if a < b {
                        (x(a), x(b))
                    } else {
                        (x(line.end), x(line.end))
                    };
                    out.select.push(Item::Rect {
                        rect: row(x0, x1 + extra),
                        color: if dark { SELECTION_ON_DARK } else { SELECTION },
                    });
                }
            }
            for g in &line.glyphs {
                let paint = l.paints.get(g.paint);
                let author = paint.and_then(|p| p.changed).and_then(Changed::color);
                let color = author.or(paint.map(|p| p.color)).unwrap_or(0);
                if let Some(e) = paint.and_then(|p| p.look.as_ref()) {
                    let ink = (color, author.is_some());
                    let origin = Point { x: ox, y: baseline };
                    self.paint_looks(e, origin, g, ink, &mut out.text);
                    continue;
                }
                out.text.push(Item::Glyphs {
                    origin: Point { x: ox, y: baseline },
                    size: g.size,
                    color: rgb(color),
                    glyphs: g.glyphs.clone(),
                });
            }
            if k == 0
                && let Some(label) = &l.label
                && !label.shaped.glyphs.is_empty()
            {
                out.text.push(Item::Glyphs {
                    origin: Point {
                        x: ox + l.label_x(),
                        y: baseline,
                    },
                    size: label.style.size,
                    color: rgb(label.paint.color),
                    glyphs: label.shaped.glyphs.clone(),
                });
            }
            if changed {
                let x = ox - 10.0;
                out.text.push(Item::Line {
                    from: Point { x, y },
                    to: Point {
                        x,
                        y: y + line.height,
                    },
                    width: 1.5,
                    color: bar,
                });
            }
            if let Some(c) = &composition {
                let (a, b) = (c.start.max(line.start), c.end.min(line.end));
                if a < b {
                    let uy = y + line.height - 1.0;
                    out.front.push(Item::Line {
                        from: Point { x: x(a), y: uy },
                        to: Point { x: x(b), y: uy },
                        width: 1.0,
                        color: CURSOR,
                    });
                }
            }
            if caret_line == Some(k)
                && let Some(c) = caret
            {
                let cx = x(c);
                out.front.push(Item::Rect {
                    rect: Rect {
                        x: cx,
                        y,
                        w: 1.0,
                        h: line.height,
                    },
                    color: l.ink.map_or(CURSOR, rgb),
                });
            }
        }
    }
}
