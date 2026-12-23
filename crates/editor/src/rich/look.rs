//! How a table looks: lines, shading, margins and the formatting its style
//! gives to the first row, bands and so on, from the markup it was read
//! from.

use ed_model::doc::{
    CharFormat, Color, Doc, ParaFormat, Row, Style, StyleKind, Table, Theme, ThemeColor, Twips,
    VMerge,
};

use super::borders::ink_on;
use super::markup::{self, Element};
use super::runs::twips;

/// Space a table cell has around its text when the file does not say.
const PAD_X: f32 = 7.2;

/// A line around a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Edge {
    pub width: f32,
    /// 0xRRGGBB.
    pub color: u32,
    pub double: bool,
}

const PLAIN: Edge = Edge {
    width: 0.75,
    color: 0,
    double: false,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Text formatting a table's style gives, below what paragraphs and text
/// say themselves.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Under {
    pub para: ParaFormat,
    pub chars: CharFormat,
    /// The colour of text without one of its own, on a dark cell.
    pub ink: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellLook {
    /// Top, right, bottom, left.
    pub edges: [Option<Edge>; 4],
    /// 0xRRGGBB.
    pub fill: Option<u32>,
    pub v_align: VAlign,
    /// Around the text: top, right, bottom, left.
    pub pad: [f32; 4],
    /// Index into [`TableLook::under`].
    pub under: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowLook {
    /// The height asked for, and whether it is exact or the least.
    pub height: Option<(f32, bool)>,
    /// Never broken across pages.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableLook {
    pub rows: Vec<RowLook>,
    pub cells: Vec<Vec<CellLook>>,
    pub under: Vec<Under>,
    /// Rows at the start that are shown again on every page.
    pub headers: usize,
    pub place: Place,
}

/// Where a table is between the margins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    /// So far in from the left margin.
    Left(f32),
    Center,
    Right,
}

/// A side that is not mentioned, has no line, or has one.
type Side = Option<Option<Edge>>;

#[derive(Clone, Copy, Debug, Default)]
struct Borders {
    /// Top, right, bottom, left.
    outer: [Side; 4],
    inside_h: Side,
    inside_v: Side,
}

fn hex(value: &str) -> Option<u32> {
    (value.len() == 6)
        .then(|| u32::from_str_radix(value, 16).ok())
        .flatten()
}

/// A color of the theme, if one is named, else the one the file wrote for
/// it: `names` are the attributes of both, of the tint and of the shade.
fn color(e: &Element, names: [&str; 4], theme: &Theme) -> Option<u32> {
    let [plain, of_theme, tint, shade] = names;
    let named = e.attr(of_theme).and_then(|name| {
        Some(match name {
            "dark1" | "text1" => ThemeColor::Text1,
            "light1" | "background1" => ThemeColor::Background1,
            "dark2" | "text2" => ThemeColor::Text2,
            "light2" | "background2" => ThemeColor::Background2,
            "accent1" => ThemeColor::Accent1,
            "accent2" => ThemeColor::Accent2,
            "accent3" => ThemeColor::Accent3,
            "accent4" => ThemeColor::Accent4,
            "accent5" => ThemeColor::Accent5,
            "accent6" => ThemeColor::Accent6,
            _ => return None,
        })
    });
    let part = |name: &str| e.attr(name).and_then(|v| u8::from_str_radix(v, 16).ok());
    let Some(color) = named else {
        return e.attr(plain).and_then(hex);
    };
    Some(theme.color_rgb(&Color::Theme {
        color,
        tint: part(tint),
        shade: part(shade),
    }))
}

const FRONT: [&str; 4] = ["color", "themeColor", "themeTint", "themeShade"];
const BACK: [&str; 4] = ["fill", "themeFill", "themeFillTint", "themeFillShade"];
const INK: [&str; 4] = ["val", "themeColor", "themeTint", "themeShade"];

fn read_side(e: &Element, theme: &Theme) -> Option<Edge> {
    match e.attr("val")? {
        "nil" | "none" => None,
        kind => Some(Edge {
            // Eighths of a point.
            width: (e.number("sz").unwrap_or(4.0) / 6.0).clamp(0.75, 16.0),
            color: color(e, FRONT, theme).unwrap_or(0),
            double: kind == "double",
        }),
    }
}

impl Borders {
    fn read(e: Option<Element>, theme: &Theme) -> Borders {
        let mut b = Borders::default();
        for side in e.iter().flat_map(|e| markup::elements(e.inner)) {
            let place = match side.name {
                "top" => &mut b.outer[0],
                "right" | "end" => &mut b.outer[1],
                "bottom" => &mut b.outer[2],
                "left" | "start" => &mut b.outer[3],
                "insideH" => &mut b.inside_h,
                "insideV" => &mut b.inside_v,
                _ => continue,
            };
            *place = Some(read_side(&side, theme));
        }
        b
    }

    fn all(edge: Edge) -> Borders {
        let side = Some(Some(edge));
        Borders {
            outer: [side; 4],
            inside_h: side,
            inside_v: side,
        }
    }

    fn overlay(&mut self, over: &Borders) {
        for (side, o) in self.outer.iter_mut().zip(over.outer) {
            *side = o.or(*side);
        }
        self.inside_h = over.inside_h.or(self.inside_h);
        self.inside_v = over.inside_v.or(self.inside_v);
    }

    /// The sides of a cell, told which of them are on the outside.
    fn of_cell(&self, outside: [bool; 4]) -> [Side; 4] {
        std::array::from_fn(|k| match (outside[k], k % 2) {
            (true, _) => self.outer[k],
            (false, 0) => self.inside_h,
            _ => self.inside_v,
        })
    }
}

/// The colour of a `w:shd`: `Some(None)` is no fill.
fn read_fill(e: Option<Element>, theme: &Theme) -> Option<Option<u32>> {
    let e = e?;
    let back = color(&e, BACK, theme);
    let front = color(&e, FRONT, theme).unwrap_or(0);
    let part = match e.attr("val") {
        Some("solid") => 100,
        Some(v) => v
            .strip_prefix("pct")
            .and_then(|p| p.parse().ok())
            .unwrap_or(0),
        None => 0,
    };
    if part == 0 {
        return Some(back);
    }
    let back = back.unwrap_or(0xFFFFFF);
    let part = part.min(100);
    let mix = |shift: u32| {
        let (f, b) = (front >> shift & 255, back >> shift & 255);
        ((f * part + b * (100 - part)) / 100) << shift
    };
    Some(Some(mix(16) | mix(8) | mix(0)))
}

/// The line above a row takes room in it, and the last one below it.
fn make_room_for_lines(rows: &mut [Vec<CellLook>]) {
    let widest = |row: &[CellLook], side: usize| {
        let widths = row.iter().filter_map(|c| c.edges[side]);
        let widths = widths.map(|e| if e.double { e.width * 3.0 } else { e.width });
        widths.fold(0.0, f32::max)
    };
    let mut before: f32 = 0.0;
    for row in rows.iter_mut() {
        let line = widest(row, 0).max(before);
        row.iter_mut().for_each(|c| c.pad[0] += line);
        before = widest(row, 2);
    }
    let last = rows.last_mut().into_iter().flatten();
    last.for_each(|c| c.pad[2] += before);
}

/// Margins in a `w:tblCellMar` or `w:tcMar`, over `pad`.
fn read_pad(e: Option<Element>, pad: &mut [f32; 4]) {
    for side in e.iter().flat_map(|e| markup::elements(e.inner)) {
        let place = match side.name {
            "top" => 0,
            "right" | "end" => 1,
            "bottom" => 2,
            "left" | "start" => 3,
            _ => continue,
        };
        if let Some(w) = side.number("w") {
            pad[place] = (w / 15.0).clamp(0.0, 200.0);
        }
    }
}

fn read_v_align(e: Option<Element>) -> Option<VAlign> {
    Some(match e?.attr("val")? {
        "center" => VAlign::Middle,
        "bottom" => VAlign::Bottom,
        _ => VAlign::Top,
    })
}

/// What a style says about one part of a table.
#[derive(Default)]
struct Part {
    borders: Borders,
    fill: Option<Option<u32>>,
    v_align: Option<VAlign>,
    under: Under,
}

impl Part {
    fn read(e: &Element, theme: &Theme) -> Part {
        let mut part = Part::default();
        if let Some(pr) = e.child("tcPr") {
            part.borders = Borders::read(pr.child("tcBorders"), theme);
            part.fill = read_fill(pr.child("shd"), theme);
            part.v_align = read_v_align(pr.child("vAlign"));
        }
        if let Some(pr) = e.child("rPr") {
            let switch = |name: &str| pr.child(name).map(|_| pr.on(name));
            let c = &mut part.under.chars;
            (c.bold, c.bold_cs) = (switch("b"), switch("b"));
            (c.italic, c.italic_cs) = (switch("i"), switch("i"));
            c.color = pr
                .child("color")
                .and_then(|e| color(&e, INK, theme))
                .map(Color::Rgb);
        }
        part
    }
}

/// The parts of a table a style can format, weakest first.
const PARTS: [&str; 12] = [
    "band1Vert",
    "band2Vert",
    "band1Horz",
    "band2Horz",
    "firstCol",
    "lastCol",
    "firstRow",
    "lastRow",
    "neCell",
    "nwCell",
    "seCell",
    "swCell",
];

/// Which parts of its style a table shows.
#[derive(Clone, Copy)]
struct Shown {
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    rows: bool,
    cols: bool,
}

impl Shown {
    fn read(e: Option<Element>) -> Shown {
        let bits = e
            .as_ref()
            .and_then(|e| u32::from_str_radix(e.attr("val")?, 16).ok())
            .unwrap_or(0x04A0);
        let on = |name: &str, bit: u32| match e.as_ref().and_then(|e| e.attr(name)) {
            Some(v) => matches!(v, "1" | "true" | "on"),
            None => bits & bit != 0,
        };
        Shown {
            first_row: on("firstRow", 0x20),
            last_row: on("lastRow", 0x40),
            first_col: on("firstColumn", 0x80),
            last_col: on("lastColumn", 0x100),
            rows: !on("noHBand", 0x200),
            cols: !on("noVBand", 0x400),
        }
    }

    /// The rows and columns of a part that cell `r`, `c` is in, if it is.
    fn area(
        &self,
        part: &str,
        (r, c): (usize, usize),
        (rows, cols): (usize, usize),
    ) -> Option<[usize; 4]> {
        let (r0, c0) = (self.first_row as usize, self.first_col as usize);
        let (r1, c1) = (
            rows.saturating_sub(self.last_row as usize),
            cols.saturating_sub(self.last_col as usize),
        );
        let inner = (r0..r1).contains(&r) && (c0..c1).contains(&c);
        let (top, bottom) = (self.first_row && r == 0, self.last_row && r + 1 == rows);
        let (left, right) = (self.first_col && c == 0, self.last_col && c + 1 == cols);
        let (last_r, last_c) = (rows.saturating_sub(1), cols.saturating_sub(1));
        let row = [r, r, 0, last_c];
        let column = [r0, r1.saturating_sub(1), c, c];
        let band_row = (r0..r1).contains(&r) && self.rows;
        match part {
            "band1Vert" if self.cols && inner && (c - c0) % 2 == 0 => Some(column),
            "band2Vert" if self.cols && inner && (c - c0) % 2 == 1 => Some(column),
            "band1Horz" if band_row && (r - r0) % 2 == 0 => Some(row),
            "band2Horz" if band_row && (r - r0) % 2 == 1 => Some(row),
            "firstCol" if left => Some([0, last_r, c, c]),
            "lastCol" if right => Some([0, last_r, c, c]),
            "firstRow" if top => Some(row),
            "lastRow" if bottom => Some(row),
            "neCell" if top && right => Some([r, r, c, c]),
            "nwCell" if top && left => Some([r, r, c, c]),
            "seCell" if bottom && right => Some([r, r, c, c]),
            "swCell" if bottom && left => Some([r, r, c, c]),
            _ => None,
        }
    }
}

/// The first grid column of every cell in a row.
pub(crate) fn columns(row: &Row) -> Vec<usize> {
    let mut at = 0;
    row.cells
        .iter()
        .map(|c| {
            let start = at;
            at += c.span.max(1) as usize;
            start
        })
        .collect()
}

/// Grid columns of a table: as many as its widest row covers.
pub(crate) fn column_count(t: &Table) -> usize {
    t.rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.span.max(1) as usize).sum())
        .max()
        .unwrap_or(1)
        .max(t.grid.len())
        .max(1)
}

/// Whether the cell of `row` starting at grid column `c` goes on the merged
/// cell above it.
fn goes_on(row: Option<&Row>, c: usize) -> bool {
    row.is_some_and(|row| {
        columns(row)
            .iter()
            .position(|x| *x == c)
            .is_some_and(|k| row.cells[k].v_merge == Some(VMerge::Continue))
    })
}

impl TableLook {
    pub fn of(doc: &Doc, t: &Table) -> TableLook {
        let root = t.origin.as_deref().and_then(markup::root);
        let pr = root.as_ref().and_then(|r| r.child("tblPr"));
        let get = |name: &str| pr.as_ref().and_then(|p| p.child(name));
        let styled = get("tblStyle").and_then(|e| e.attr("val"));
        let default = doc.default_style(StyleKind::Table).map(|s| s.id.as_str());
        let chain: Vec<&Style> = styled
            .or(default)
            .map(|id| doc.style_chain(id))
            .unwrap_or_default();

        let mut borders = match t.origin {
            // The file writer gives a new table single lines all round.
            None => Borders::all(PLAIN),
            Some(_) => Borders::default(),
        };
        let mut pad = [0.0, PAD_X, 0.0, PAD_X];
        let mut whole = Part::default();
        let mut parts: Vec<Vec<Part>> = PARTS.iter().map(|_| Vec::new()).collect();
        for style in &chain {
            whole.under.para = whole.under.para.overlay(&style.para);
            whole.under.chars = whole.under.chars.overlay(&style.chars);
            let Some(root) = style.origin.as_deref().and_then(markup::root) else {
                continue;
            };
            if let Some(p) = root.child("tblPr") {
                borders.overlay(&Borders::read(p.child("tblBorders"), &doc.theme));
                read_pad(p.child("tblCellMar"), &mut pad);
            }
            let own = Part::read(&root, &doc.theme);
            whole.borders.overlay(&own.borders);
            whole.fill = own.fill.or(whole.fill);
            whole.v_align = own.v_align.or(whole.v_align);
            for e in markup::elements(root.inner) {
                if e.name == "tblStylePr"
                    && let Some(k) = PARTS.iter().position(|p| Some(*p) == e.attr("type"))
                {
                    parts[k].push(Part::read(&e, &doc.theme));
                }
            }
        }
        borders.overlay(&Borders::read(get("tblBorders"), &doc.theme));
        read_pad(get("tblCellMar"), &mut pad);
        let shown = Shown::read(get("tblLook"));
        let place = match get("jc").and_then(|e| e.attr("val")) {
            Some("center") => Place::Center,
            Some("right" | "end") => Place::Right,
            _ => Place::Left(
                get("tblInd")
                    .filter(|e| matches!(e.attr("type"), None | Some("dxa")))
                    .and_then(|e| e.number("w"))
                    .map_or(0.0, |w| twips(w.clamp(-3000.0, 10000.0) as Twips)),
            ),
        };

        let size = (t.rows.len(), column_count(t));
        let mut out = TableLook {
            rows: Vec::with_capacity(t.rows.len()),
            cells: Vec::with_capacity(t.rows.len()),
            under: vec![whole.under.clone()],
            headers: 0,
            place,
        };
        for (r, row) in t.rows.iter().enumerate() {
            let root = row.origin.as_deref().and_then(markup::root);
            let pr = root.as_ref().and_then(|e| e.child("trPr"));
            let mut look = RowLook::default();
            if let Some(pr) = &pr {
                look.whole = pr.on("cantSplit");
                look.height = pr.child("trHeight").and_then(|e| {
                    let h = twips(e.number("val")?.clamp(0.0, 31680.0) as Twips);
                    Some((h, e.attr("hRule") == Some("exact")))
                });
                if out.headers == r && pr.on("tblHeader") {
                    out.headers += 1;
                }
            }
            out.rows.push(look);
            let starts = columns(row);
            let cells = row.cells.iter().zip(&starts).map(|(cell, &c)| {
                let last = c + cell.span.max(1) as usize - 1;
                let outside =
                    |[r0, r1, c0, c1]: [usize; 4]| [r == r0, last >= c1, r == r1, c <= c0];
                let everything = [0, size.0 - 1, 0, size.1 - 1];
                let mut sides = borders.of_cell(outside(everything));
                let mut fill = None;
                let mut v_align = VAlign::Top;
                let mut under = out.under[0].clone();
                let mut take = |p: &Part, area: [usize; 4]| {
                    let over = p.borders.of_cell(outside(area));
                    for (side, o) in sides.iter_mut().zip(over) {
                        *side = o.or(*side);
                    }
                    fill = p.fill.or(fill);
                    v_align = p.v_align.unwrap_or(v_align);
                    under.chars = under.chars.overlay(&p.under.chars);
                };
                take(&whole, everything);
                for (name, styles) in PARTS.iter().zip(&parts) {
                    if let Some(area) = shown.area(name, (r, c), size) {
                        styles.iter().for_each(|p| take(p, area));
                    }
                }
                let mut pad = pad;
                let root = cell.origin.as_deref().and_then(markup::root);
                if let Some(pr) = root.and_then(|e| e.child("tcPr")) {
                    let own = Borders::read(pr.child("tcBorders"), &doc.theme);
                    for (side, o) in sides.iter_mut().zip(own.outer) {
                        *side = o.or(*side);
                    }
                    fill = read_fill(pr.child("shd"), &doc.theme).or(fill);
                    v_align = read_v_align(pr.child("vAlign")).unwrap_or(v_align);
                    read_pad(pr.child("tcMar"), &mut pad);
                }
                let mut edges = sides.map(Option::flatten);
                // No lines inside a merged cell.
                if cell.v_merge == Some(VMerge::Continue) && r > 0 {
                    edges[0] = None;
                }
                if cell.v_merge.is_some() && goes_on(t.rows.get(r + 1), c) {
                    edges[2] = None;
                }
                under.ink = fill.flatten().and_then(ink_on);
                let under = match out.under.iter().position(|u| *u == under) {
                    Some(k) => k,
                    None => {
                        out.under.push(under);
                        out.under.len() - 1
                    }
                };
                CellLook {
                    edges,
                    fill: fill.flatten(),
                    v_align,
                    pad,
                    under,
                }
            });
            let cells = cells.collect();
            out.cells.push(cells);
        }
        make_room_for_lines(&mut out.cells);
        // Until 2010 the text of a table was at the margin, not its line.
        if let Place::Left(x) = &mut out.place
            && doc.word_version() < 15
        {
            let first = out.cells.first().and_then(|r| r.first());
            *x -= first.map_or(0.0, |c| c.pad[3]);
        }
        if out.headers == t.rows.len() {
            out.headers = 0;
        }
        out
    }
}
