//! The display list of what is visible: pages, text, selection, caret.
//! x is from the page's left edge, y from the viewport's top.

use std::ops::Range;

use ed_model::doc::{Block, BlockId, HeaderKind, Pos};
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::Shaper;

use super::core::{CELL_PAD_X, Core, Geom, OPAQUE_HEIGHT};
use super::runs::ObjectKind;

const SELECTION: Color = Color(0xB4D5FEFF);
const CURSOR: Color = Color(0x000000FF);
const PAGE: Color = Color(0xFFFFFFFF);
const PAGE_EDGE: Color = Color(0xC8C8C8FF);
const OPAQUE_FILL: Color = Color(0xE4E4E4FF);
const OPAQUE_TEXT: Color = Color(0x555555FF);
const TABLE_LINE: Color = Color(0x000000FF);

const HEADER_EDGE: Color = Color(0x4A6FA5FF);

/// Half way to the white of the paper, for text that is not being edited.
fn fade(items: &mut [Item]) {
    for item in items {
        if let Item::Glyphs { color, .. } | Item::Line { color, .. } = item {
            let c = color.0 >> 8;
            color.0 = ((((c >> 1) & 0x7F7F7F) + 0x808080) << 8) | 0xFF;
        }
    }
}

/// A position's place in reading order.
type Key = (usize, usize, usize);

fn rgb(c: u32) -> Color {
    Color((c << 8) | 0xFF)
}

#[derive(Default)]
struct Layers {
    back: Vec<Item>,
    select: Vec<Item>,
    text: Vec<Item>,
    front: Vec<Item>,
}

impl<S: Shaper> Core<S> {
    pub(crate) fn display_list(&mut self) -> DisplayList {
        self.settle();
        let top = self.view_top();
        let vh = self.view_height as f64;
        let mut out = Layers::default();
        let total = self.pages_total();
        let pages: Vec<usize> = (self.page_of(top)..total)
            .take_while(|p| self.page_top(*p) < top + vh)
            .collect();
        for &p in &pages {
            let sheet = self.page_sheet(p);
            let y = (self.page_top(p) - top) as f32;
            let paper = Rect::new(sheet.x, y, sheet.width, sheet.pages.height as f32);
            let edge = Rect::new(paper.x - 1.0, y - 1.0, paper.w + 2.0, paper.h + 2.0);
            if !self.printing {
                out.back.push(Item::Rect {
                    rect: edge,
                    color: PAGE_EDGE,
                });
                out.back.push(Item::Rect {
                    rect: paper,
                    color: PAGE,
                });
            }
        }
        let editing = self.editing;
        let start = self.scroll_item;
        self.in_body(|c| c.paint_flow(start, top, editing.is_none(), &mut out));
        if editing.is_some() && !self.printing {
            fade(&mut out.text);
        }
        for &p in &pages {
            for kind in [HeaderKind::Header, HeaderKind::Footer] {
                let mut layers = Layers::default();
                if editing.is_some_and(|e| e.page == p && e.place.kind == kind) {
                    self.paint_flow(0, top, true, &mut layers);
                    self.paint_header_edge(p, kind, top, &mut layers);
                } else if let Some(place) = self.header_at(p, kind) {
                    self.in_header(place, p, |c| c.paint_flow(0, top, false, &mut layers));
                    if editing.is_none() && !self.printing {
                        fade(&mut layers.text);
                    }
                }
                out.back.extend(layers.back);
                out.select.extend(layers.select);
                out.text.extend(layers.text);
                out.front.extend(layers.front);
            }
        }
        let mut items = out.back;
        items.extend(out.select);
        items.extend(out.text);
        items.extend(out.front);
        DisplayList { items }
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
        let (label, y) = match kind {
            HeaderKind::Header => ("Header", y + 13.0),
            HeaderKind::Footer => ("Footer", y - 5.0),
        };
        out.text.push(Item::Glyphs {
            origin: Point {
                x: sheet.x + 8.0,
                y,
            },
            size: 11.0,
            color: HEADER_EDGE,
            glyphs: self.shaper.shape(label, 11.0).glyphs,
        });
    }

    /// Paints the visible part of the flow in the fields from item `i` on;
    /// `active` is whether the selection is in it.
    fn paint_flow(&mut self, mut i: usize, top: f64, active: bool, out: &mut Layers) {
        let vh = self.view_height as f64;
        let sel = self.ordered();
        let sel = (active && !self.printing && sel.0 != sel.1).then_some(sel);
        let sel_keys = sel.map(|(a, b)| (self.key(a), self.key(b)));
        while i < self.items.len() && self.item_top(i) < top + vh {
            self.ensure_item(i);
            let item_top = self.item_top(i);
            let sheet = self.sheet(i);
            let id = self.items[i].id;
            match self.doc.block(id) {
                Some(Block::Paragraph(_)) => {
                    let x = sheet.left;
                    self.paint_para(id, x, item_top, top, sel, sel_keys, active, out);
                }
                Some(Block::Table(_)) => {
                    let Some(Geom::Table { rows, .. }) = self.items[i].geom.clone() else {
                        i += 1;
                        continue;
                    };
                    for row in &rows {
                        let ry = item_top + row.top as f64;
                        if ry > top + vh || ry + (row.height as f64) < top {
                            continue;
                        }
                        let y = (ry - top) as f32;
                        for cell in &row.cells {
                            let x = sheet.left + cell.x;
                            let edges = [
                                (x, y, x + cell.w, y),
                                (x, y + row.height, x + cell.w, y + row.height),
                                (x, y, x, y + row.height),
                                (x + cell.w, y, x + cell.w, y + row.height),
                            ];
                            for (x0, y0, x1, y1) in edges {
                                out.back.push(Item::Line {
                                    from: Point { x: x0, y: y0 },
                                    to: Point { x: x1, y: y1 },
                                    width: 0.75,
                                    color: TABLE_LINE,
                                });
                            }
                            for (b, py) in &cell.paras {
                                let px = x + CELL_PAD_X;
                                self.paint_para(
                                    *b,
                                    px,
                                    ry + *py as f64,
                                    top,
                                    sel,
                                    sel_keys,
                                    active,
                                    out,
                                );
                            }
                            for (by, bh, label) in &cell.boxes {
                                let r = Rect {
                                    x: x + CELL_PAD_X,
                                    y: y + by,
                                    w: (cell.w - 2.0 * CELL_PAD_X).max(4.0),
                                    h: *bh - 2.0,
                                };
                                self.paint_box(r, label, out);
                            }
                        }
                    }
                }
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
            i += 1;
        }
    }

    fn paint_box(&self, r: Rect, label: &str, out: &mut Layers) {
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

    #[allow(clippy::too_many_arguments)]
    fn paint_para(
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
        let vh = self.view_height as f64;
        let text = self.para_text(id).to_string();
        let selected = self.selected_in(id, text.len(), sel, keys);
        let head = self.sel.head;
        let caret =
            (active && !self.printing && self.show_cursor && sel.is_none() && head.block == id)
                .then_some(head.offset);
        let composition = self
            .composition
            .as_ref()
            .filter(|(b, _)| active && *b == id)
            .map(|(_, r)| r.clone());
        let upstream = self.upstream;
        let Some(l) = self.layouts.get(&id) else {
            return;
        };
        let caret_line = caret.map(|c| l.line_index(c, upstream));
        for (k, line) in l.lines.iter().enumerate() {
            let line_top = oy + line.top as f64;
            if line_top > view_top + vh || line_top + (line.height as f64) < view_top {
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
            // Highlight, decorations and objects, run by run.
            for r in &l.shaped.runs {
                let (a, b) = (r.text.start.max(line.start), r.text.end.min(line.end));
                if a >= b {
                    continue;
                }
                let Some(paint) = l.paints.get(r.style) else {
                    continue;
                };
                if let Some(h) = paint.highlight {
                    out.back.push(Item::Rect {
                        rect: row(x(a), x(b)),
                        color: rgb(h),
                    });
                }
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
                        ObjectKind::Text(shaped) => out.text.push(Item::Glyphs {
                            origin: Point {
                                x: x0,
                                y: baseline - paint.raise,
                            },
                            size: r.size,
                            color: rgb(paint.color),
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
                if paint.underline || paint.strike || paint.double_strike {
                    let visible = if b == line.end {
                        a + text[a..b].trim_end().len()
                    } else {
                        b
                    };
                    if visible > a {
                        let (x0, x1) = (x(a), x(visible));
                        let w = (r.size / 18.0).max(1.0);
                        let color = rgb(paint.color);
                        let mut line_at = |yy: f32| {
                            out.text.push(Item::Line {
                                from: Point { x: x0, y: yy },
                                to: Point { x: x1, y: yy },
                                width: w,
                                color,
                            });
                        };
                        let base = baseline - paint.raise;
                        if paint.underline {
                            let uy = (base + (r.size * 0.12).max(1.5)).round() + 0.5;
                            line_at(uy);
                            if paint.double_underline {
                                line_at(uy + 2.0 * w);
                            }
                        }
                        if paint.strike {
                            line_at(base - r.size * 0.27);
                        }
                        if paint.double_strike {
                            line_at(base - r.size * 0.22);
                            line_at(base - r.size * 0.32);
                        }
                    }
                }
            }
            if let Some((range, past)) = &selected {
                let last = k + 1 == l.lines.len();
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
                        color: SELECTION,
                    });
                }
            }
            for g in &line.glyphs {
                let color = l.paints.get(g.paint).map_or(0, |p| p.color);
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
                    color: CURSOR,
                });
            }
        }
    }
}
