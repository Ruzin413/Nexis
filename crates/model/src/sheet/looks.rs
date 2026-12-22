//! The built-in styles of tables and pivot tables.

use super::{
    Border, BorderLine, Borders, CellRef, LineKind, Pivot, PivotAxis, PivotForm, PivotLine, Table,
};

/// Every style in a line: its name, then for each of its elements the number
/// Excel gives the element and what it sets. `B` is bold; `f` and `i` are the
/// colours of the font and the inside; `l`, `t`, `b`, `r`, `v` and `h` are
/// lines at a side or between cells. A line is `n` thin, `m` medium, `k`
/// thick or `d` double. Colours are places in the theme, with a tint in
/// percent. Read from Excel with `TableStyle.TableStyleElements`.
const STYLES: &str = include_str!("looks.tsv");

/// The colours of a workbook, in the order files count them: light 1, dark 1,
/// light 2, dark 2 and the six accents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme(pub [u32; 10]);

impl Default for Theme {
    fn default() -> Self {
        Theme([
            0xFFFFFF, 0x000000, 0xE7E6E6, 0x44546A, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
            0x5B9BD5, 0x70AD47,
        ])
    }
}

/// What a style gives a cell. The cell's own formatting goes before it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TableLook {
    pub bold: bool,
    pub font: Option<u32>,
    pub fill: Option<u32>,
    pub borders: Borders,
}

#[derive(Clone, Copy, Debug, Default)]
struct Element {
    bold: bool,
    font: Option<u32>,
    fill: Option<u32>,
    outside: Borders,
    /// Between the cells of a row, and between those of a column.
    between: (Option<Border>, Option<Border>),
}

/// A style ready for painting. Make it once for a table, not for every cell.
#[derive(Clone, Debug)]
pub struct TableLooks {
    elements: Vec<Option<Element>>,
}

const WHOLE: usize = 0;
const HEADER: usize = 1;
const TOTAL: usize = 2;
const FIRST_COL: usize = 3;
const LAST_COL: usize = 4;
const ROW_STRIPES: usize = 5;
const COL_STRIPES: usize = 7;
const CORNERS: usize = 9;
const SUBTOTAL_COLS: usize = 13;
const SUBTOTAL_ROWS: usize = 16;
const COL_HEADINGS: usize = 20;
const ROW_HEADINGS: usize = 23;
const FILTER_NAMES: usize = 26;
const FILTER_CHOICES: usize = 27;
const ELEMENTS: usize = 28;

/// Where a cell is in the area of an element.
#[derive(Clone, Copy)]
struct Place {
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
}

impl Place {
    fn of(at: (u32, u32), rows: (u32, u32), cols: (u32, u32)) -> Place {
        Place {
            first_row: at.0 == rows.0,
            last_row: at.0 == rows.1,
            first_col: at.1 == cols.0,
            last_col: at.1 == cols.1,
        }
    }
}

/// The names of the styles, in the order Excel shows them: those for tables,
/// or those for pivot tables.
pub fn style_names(pivot: bool) -> impl Iterator<Item = &'static str> {
    let names = STYLES.lines().filter_map(|l| l.split('\t').next());
    names.filter(move |n| n.starts_with("Pivot") == pivot)
}

impl TableLooks {
    /// `None` for a name Excel does not have.
    pub fn new(style: &str, theme: &Theme) -> Option<TableLooks> {
        let mut parts = STYLES
            .lines()
            .find_map(|l| l.strip_prefix(style)?.strip_prefix('\t'))?
            .split('\t');
        let mut elements = vec![None; ELEMENTS];
        for element in &mut parts {
            let mut words = element.split(' ');
            let i: usize = words.next()?.parse().ok()?;
            let mut e = Element::default();
            for w in words {
                match w.split_at(1) {
                    ("B", _) => e.bold = true,
                    ("f", c) => e.font = color(c, theme),
                    ("i", c) => e.fill = color(c, theme),
                    (side, rest) => {
                        let (line, c) = rest.split_at(1);
                        let border = Some(Border {
                            line: match line {
                                "m" => BorderLine::Medium,
                                "k" => BorderLine::Thick,
                                "d" => BorderLine::Double,
                                _ => BorderLine::Thin,
                            },
                            color: color(c, theme),
                        });
                        match side {
                            "l" => e.outside.left = border,
                            "r" => e.outside.right = border,
                            "t" => e.outside.top = border,
                            "b" => e.outside.bottom = border,
                            "v" => e.between.0 = border,
                            _ => e.between.1 = border,
                        }
                    }
                }
            }
            *elements.get_mut(i)? = Some(e);
        }
        Some(TableLooks { elements })
    }

    /// Puts an element over what is there.
    fn add(&self, look: &mut TableLook, element: usize, at: Place) {
        let Some(e) = self.elements.get(element).copied().flatten() else {
            return;
        };
        look.bold |= e.bold;
        look.font = e.font.or(look.font);
        look.fill = e.fill.or(look.fill);
        let side = |edge: bool, outside, between| if edge { outside } else { between };
        let b = &mut look.borders;
        b.left = side(at.first_col, e.outside.left, e.between.0).or(b.left);
        b.right = side(at.last_col, e.outside.right, e.between.0).or(b.right);
        b.top = side(at.first_row, e.outside.top, e.between.1).or(b.top);
        b.bottom = side(at.last_row, e.outside.bottom, e.between.1).or(b.bottom);
    }

    /// The look of a cell of a table.
    pub fn table(&self, t: &Table, at: CellRef) -> TableLook {
        let mut look = TableLook::default();
        if !t.range.contains(at) {
            return look;
        }
        let data = t.data();
        let (rows, cols) = ((t.range.top, t.range.bottom), (t.range.left, t.range.right));
        let place = |rows, cols| Place::of((at.row, at.col), rows, cols);
        let (row, col) = ((at.row, at.row), (at.col, at.col));
        self.add(&mut look, WHOLE, place(rows, cols));
        if data.contains(at) {
            let body = (data.top, data.bottom);
            if t.col_stripes {
                let stripe = ((at.col - cols.0) % 2) as usize;
                self.add(&mut look, COL_STRIPES + stripe, place(body, col));
            }
            if t.row_stripes {
                let stripe = ((at.row - data.top) % 2) as usize;
                self.add(&mut look, ROW_STRIPES + stripe, place(row, cols));
            }
        }
        if t.last_col && at.col == cols.1 {
            self.add(&mut look, LAST_COL, place(rows, col));
        }
        if t.first_col && at.col == cols.0 {
            self.add(&mut look, FIRST_COL, place(rows, col));
        }
        let ends = [(t.header, rows.0, HEADER, 0), (t.totals, rows.1, TOTAL, 2)];
        for (there, line, element, corners) in ends {
            if !there || at.row != line {
                continue;
            }
            self.add(&mut look, element, place(row, cols));
            if t.first_col && at.col == cols.0 {
                self.add(&mut look, CORNERS + corners, place(row, col));
            }
            if t.last_col && at.col == cols.1 {
                self.add(&mut look, CORNERS + corners + 1, place(row, col));
            }
        }
        look
    }
}

impl TableLooks {
    /// The look of a cell of a pivot table or its filters.
    pub fn pivot(&self, p: &Pivot, at: CellRef) -> TableLook {
        let mut look = TableLook::default();
        let r = p.range;
        if let Some(f) = p.filter_range().filter(|f| f.contains(at)) {
            let element = if at.col == f.left {
                FILTER_NAMES
            } else {
                FILTER_CHOICES
            };
            let place = Place::of((at.row, at.col), (f.top, f.bottom), (at.col, at.col));
            self.add(&mut look, element, place);
            return look;
        }
        if !r.contains(at) {
            return look;
        }
        let layout = &*p.layout;
        let (row, col) = (at.row - r.top, at.col - r.left);
        let (last_row, last_col) = (r.bottom - r.top, r.right - r.left);
        let (head_rows, head_cols) = (layout.header_rows, layout.header_cols);
        let row_line = row
            .checked_sub(head_rows)
            .and_then(|i| layout.rows.get(i as usize));
        let col_line = col
            .checked_sub(head_cols)
            .and_then(|i| layout.cols.get(i as usize));
        // Totals of rows stand in the last columns, one for each value.
        let total = |lines: &[PivotLine]| {
            let ends = lines
                .iter()
                .rev()
                .take_while(|l| l.kind == LineKind::GrandTotal);
            ends.count() as u32
        };
        // A single value without fields above it is a total too.
        let bare = p.values.len() <= 1 && !p.cols.iter().any(|a| matches!(a, PivotAxis::Field(_)));
        let total_cols = match bare {
            true => layout.cols.len() as u32,
            false => total(&layout.cols),
        };
        let before_totals = last_col.saturating_sub(total_cols);
        let mut add = |element: usize, rows: (u32, u32), cols: (u32, u32)| {
            self.add(&mut look, element, Place::of((row, col), rows, cols));
        };
        add(WHOLE, (0, last_row), (0, last_col));
        let body_rows = (head_rows, last_row);
        if row_line.is_some() {
            if p.col_stripes && col_line.is_some() {
                let stripe = ((col - head_cols) % 2) as usize;
                add(COL_STRIPES + stripe, body_rows, (col, col));
            }
            if p.row_stripes {
                let stripe = ((row - head_rows) % 2) as usize;
                add(ROW_STRIPES + stripe, (row, row), (0, last_col));
            }
        }
        if p.row_headers && row >= head_rows && col < head_cols {
            add(FIRST_COL, body_rows, (0, head_cols - 1));
        }
        // The line with the captions of the fields above the columns.
        let captions = u32::from(head_rows > 1);
        if p.col_headers && row < head_rows {
            add(HEADER, (0, head_rows - 1), (0, last_col));
            if head_rows > 1 && row < head_rows - 1 && col < head_cols {
                add(CORNERS, (0, head_rows - 2), (0, head_cols - 1));
            }
        }
        if let Some(line) = col_line {
            let level = (line.level % 3) as usize;
            // It begins at its caption.
            let top = captions + line.level;
            if line.kind == LineKind::Subtotal && row >= top {
                add(SUBTOTAL_COLS + level, (top, last_row), (col, col));
            }
            if p.col_headers && row >= captions && row < head_rows {
                let depth = row - captions;
                let (level, rows) = match line.kind {
                    LineKind::Subtotal if depth >= line.level => {
                        (line.level, (captions + line.level, head_rows - 1))
                    }
                    _ => (depth, (row, row)),
                };
                if line.kind != LineKind::GrandTotal && !bare {
                    add(
                        COL_HEADINGS + (level % 3) as usize,
                        rows,
                        (head_cols, before_totals),
                    );
                }
            }
        }
        if let Some(line) = row_line {
            let level = (line.level % 3) as usize;
            let from = if p.form == PivotForm::Compact {
                0
            } else {
                line.level
            };
            match line.kind {
                LineKind::Subtotal if col >= from => {
                    add(SUBTOTAL_ROWS + level, (row, row), (from, before_totals));
                }
                LineKind::Group if p.row_headers && col >= from => {
                    add(ROW_HEADINGS + level, (row, row), (from, before_totals));
                }
                LineKind::Item | LineKind::Subtotal
                    if p.row_headers && p.form == PivotForm::Tabular && col + 1 < head_cols =>
                {
                    // As far as the item goes that the label is for.
                    let same = |i: Option<u32>| {
                        let other = i.and_then(|i| layout.rows.get(i as usize));
                        other.is_some_and(|o| {
                            let n = col as usize + 1;
                            (o.kind != LineKind::Subtotal || o.level > col)
                                && o.items.get(..n) == line.items.get(..n)
                        })
                    };
                    let i = row - head_rows;
                    let above = u32::from(same(i.checked_sub(1)));
                    let rows = (row - above, row + u32::from(same(Some(i + 1))));
                    add(ROW_HEADINGS + (col % 3) as usize, rows, (col, col));
                }
                _ => {}
            }
        }
        if col_line.is_some_and(|l| bare || l.kind == LineKind::GrandTotal) && row >= captions {
            add(
                LAST_COL,
                (captions, last_row),
                (before_totals + 1, last_col),
            );
        }
        let total_rows = total(&layout.rows);
        if row_line.is_some_and(|l| l.kind == LineKind::GrandTotal) {
            add(TOTAL, (last_row + 1 - total_rows, last_row), (0, last_col));
        }
        look
    }
}

fn color(text: &str, theme: &Theme) -> Option<u32> {
    let (place, tint) = text.split_once(':').unwrap_or((text, "0"));
    let color = theme.0.get(place.parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(apply_tint(*color, tint.parse::<f64>().ok()? / 100.0))
}

/// Excel's tint: a lightness change in HLS space. Excel works in whole
/// numbers on a 0-240 scale (the Windows colour dialog's), and its results
/// differ from floating-point HSL in the last bit, so this does the same.
pub fn apply_tint(rgb: u32, tint: f64) -> u32 {
    if tint == 0.0 || !tint.is_finite() {
        return rgb;
    }
    let (h, l, s) = rgb_to_hls(rgb);
    let lf = l as f64;
    let l = if tint < 0.0 {
        lf * (1.0 + tint)
    } else {
        lf * (1.0 - tint) + HLS_MAX as f64 * tint
    };
    hls_to_rgb(h, (l.floor() as i64).clamp(0, HLS_MAX), s)
}

const HLS_MAX: i64 = 240;
const RGB_MAX: i64 = 255;

fn rgb_to_hls(rgb: u32) -> (i64, i64, i64) {
    let r = i64::from((rgb >> 16) & 0xFF);
    let g = i64::from((rgb >> 8) & 0xFF);
    let b = i64::from(rgb & 0xFF);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = ((max + min) * HLS_MAX + RGB_MAX) / (2 * RGB_MAX);
    if max == min {
        return (HLS_MAX * 2 / 3, l, 0);
    }
    let s = if l <= HLS_MAX / 2 {
        ((max - min) * HLS_MAX + (max + min) / 2) / (max + min)
    } else {
        ((max - min) * HLS_MAX + (2 * RGB_MAX - max - min) / 2) / (2 * RGB_MAX - max - min)
    };
    let delta = |c: i64| ((max - c) * (HLS_MAX / 6) + (max - min) / 2) / (max - min);
    let mut h = if r == max {
        delta(b) - delta(g)
    } else if g == max {
        HLS_MAX / 3 + delta(r) - delta(b)
    } else {
        2 * HLS_MAX / 3 + delta(g) - delta(r)
    };
    if h < 0 {
        h += HLS_MAX;
    }
    if h > HLS_MAX {
        h -= HLS_MAX;
    }
    (h, l, s)
}

fn hls_to_rgb(h: i64, l: i64, s: i64) -> u32 {
    let byte = |v: i64| v.clamp(0, 255) as u32;
    if s == 0 {
        let v = byte((l * RGB_MAX + HLS_MAX / 2) / HLS_MAX);
        return (v << 16) | (v << 8) | v;
    }
    let m2 = if l <= HLS_MAX / 2 {
        (l * (HLS_MAX + s) + HLS_MAX / 2) / HLS_MAX
    } else {
        l + s - (l * s + HLS_MAX / 2) / HLS_MAX
    };
    let m1 = 2 * l - m2;
    let hue = |mut h: i64| {
        if h < 0 {
            h += HLS_MAX;
        }
        if h > HLS_MAX {
            h -= HLS_MAX;
        }
        let n = if h < HLS_MAX / 6 {
            m1 + ((m2 - m1) * h + HLS_MAX / 12) / (HLS_MAX / 6)
        } else if h < HLS_MAX / 2 {
            m2
        } else if h < HLS_MAX * 2 / 3 {
            m1 + ((m2 - m1) * (HLS_MAX * 2 / 3 - h) + HLS_MAX / 12) / (HLS_MAX / 6)
        } else {
            m1
        };
        byte((n * RGB_MAX + HLS_MAX / 2) / HLS_MAX)
    };
    (hue(h + HLS_MAX / 3) << 16) | (hue(h) << 8) | hue(h - HLS_MAX / 3)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sheet::{CellRange, TableColumn};

    /// The line between two cells: the heavier of what both say, or the
    /// darker of two alike.
    fn between(a: Option<Border>, b: Option<Border>) -> Option<(BorderLine, u32)> {
        let weight = |b: &Border| match b.line {
            BorderLine::Thin => 1,
            BorderLine::Medium => 2,
            BorderLine::Double => 3,
            _ => 4,
        };
        let light = |b: &Border| {
            let c = b.color.unwrap_or(0);
            (c >> 16) + (c >> 8 & 0xFF) + (c & 0xFF)
        };
        let border = match (a, b) {
            (Some(a), Some(b))
                if weight(&a) > weight(&b) || weight(&a) == weight(&b) && light(&a) < light(&b) =>
            {
                Some(a)
            }
            (a, b) => b.or(a),
        };
        border.map(|b| (b.line, b.color.unwrap_or(0)))
    }

    fn line(text: &str) -> Option<(BorderLine, u32)> {
        let mut parts = text.split('/');
        let line = match (parts.next()?, parts.next()?) {
            ("1", "2") => BorderLine::Thin,
            ("1", "-4138") => BorderLine::Medium,
            ("1", "4") => BorderLine::Thick,
            ("-4119", _) => BorderLine::Double,
            other => panic!("{other:?}"),
        };
        Some((line, u32::from_str_radix(parts.next()?, 16).unwrap()))
    }

    /// Compares looks with a line of cells for each row, as Excel showed
    /// them: font, inside, then the lines left, above, right and below.
    pub(crate) fn compare<'a>(
        title: &str,
        (top, left): (u32, u32),
        lines: impl Iterator<Item = &'a str>,
        look: impl Fn(u32, u32) -> TableLook,
        wrong: &mut Vec<String>,
    ) {
        for (row, l) in (top..).zip(lines) {
            for (col, want) in (left..).zip(l.split('\t')) {
                let is = look(row, col);
                let want: Vec<&str> = want.split(',').collect();
                let hex = |c: u32| format!("{c:06X}");
                let bold = if is.bold { "B" } else { "-" };
                let font = format!("{bold}{}", hex(is.font.unwrap_or(0)));
                let fill = is.fill.map_or("-".to_owned(), hex);
                if font != want[0] || fill != want[1] {
                    wrong.push(format!("{title} {row},{col}: {font} {fill}, not {want:?}"));
                }
                let b = is.borders;
                let sides = [
                    between(look(row, col - 1).borders.right, b.left),
                    between(look(row - 1, col).borders.bottom, b.top),
                    between(b.right, look(row, col + 1).borders.left),
                    between(b.bottom, look(row + 1, col).borders.top),
                ];
                for (side, is) in sides.into_iter().enumerate() {
                    if is != line(want[side + 2]) {
                        let want = want[side + 2];
                        wrong.push(format!("{title} {row},{col} side {side}: {is:X?}, {want}"));
                    }
                }
            }
        }
    }

    /// Tables in B3:F9 with a header and totals, as Excel showed them.
    #[test]
    fn tables_look_as_in_excel() {
        let text = include_str!("../../tests/data/table-looks.txt");
        let mut wrong = Vec::new();
        for block in text.split("\n# ").skip(1) {
            let mut lines = block.lines();
            let title = lines.next().unwrap();
            let (style, flags) = title.split_once('\t').unwrap();
            let flags = flags.as_bytes();
            let table = Table {
                range: CellRange {
                    top: 2,
                    left: 1,
                    bottom: 8,
                    right: 5,
                },
                header: true,
                totals: true,
                columns: vec![TableColumn::default(); 5],
                first_col: flags[0] == b'1',
                last_col: flags[1] == b'1',
                row_stripes: flags[2] == b'1',
                col_stripes: flags[3] == b'1',
                ..Table::default()
            };
            let looks = TableLooks::new(style, &Theme::default()).unwrap();
            let look = |row, col| looks.table(&table, CellRef { row, col });
            compare(title, (2, 1), lines, look, &mut wrong);
        }
        assert!(
            wrong.is_empty(),
            "{} {:#?}",
            wrong.len(),
            &wrong[..40.min(wrong.len())]
        );
    }

    /// Read from Excel: `Interior.TintAndShade` set, `Interior.Color` read.
    #[test]
    fn tints_of_black_and_white() {
        let light = [
            (-0.05, 0xF2F2F2),
            (-0.15, 0xD9D9D9),
            (-0.25, 0xBFBFBF),
            (-0.35, 0xA6A6A6),
        ];
        let dark = [
            (0.5, 0x808080),
            (0.35, 0x595959),
            (0.25, 0x404040),
            (0.15, 0x262626),
        ];
        for (tint, want) in light {
            assert_eq!(apply_tint(0xFFFFFF, tint), want, "{tint}");
        }
        for (tint, want) in dark {
            assert_eq!(apply_tint(0, tint), want, "{tint}");
        }
    }

    #[test]
    fn every_style_can_be_read() {
        assert_eq!(
            (style_names(false).count(), style_names(true).count()),
            (60, 84)
        );
        for name in style_names(false).chain(style_names(true)) {
            assert!(TableLooks::new(name, &Theme::default()).is_some(), "{name}");
        }
        for bad in ["", "TableStyleLight", "TableStyleLight99", "Table\tStyle"] {
            assert!(TableLooks::new(bad, &Theme::default()).is_none(), "{bad}");
        }
    }
}
