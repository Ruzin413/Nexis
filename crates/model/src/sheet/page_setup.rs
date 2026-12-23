//! How a sheet goes on paper, and how it is shown on the screen.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::header::PicturePlace;
use super::{CellRange, CellRef, DefinedName, Workbook};
use crate::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};

/// The smallest and largest scale in percent.
pub const MIN_PRINT_SCALE: u16 = 10;
pub const MAX_PRINT_SCALE: u16 = 400;
/// The least and most a sheet is made smaller or larger, in percent.
pub const MIN_ZOOM: u16 = 10;
pub const MAX_ZOOM: u16 = 400;
/// Excel's limit of breaks set by hand, for rows and for columns.
pub const MAX_BREAKS: usize = 1026;
/// Excel counts a header or footer in UTF-16 code units, codes included.
pub const MAX_HEADER: usize = 255;

/// Excel calls the cells to print and the lines on every page so.
pub const PRINT_AREA: &str = "_xlnm.Print_Area";
pub const PRINT_TITLES: &str = "_xlnm.Print_Titles";

/// What the Page Setup dialog of a spreadsheet holds, but for the print
/// area and the titles: those are defined names, see
/// [`Workbook::print_area`].
#[derive(Clone, Debug, PartialEq)]
pub struct PageSetup {
    pub paper: Paper,
    pub landscape: bool,
    pub margins: Margins,
    /// Percent; counts unless `fit.on`.
    pub scale: u16,
    pub fit: Fit,
    pub header: HeaderFooter,
    /// Rows before which a new page starts by hand. Never 0.
    pub row_breaks: BTreeSet<u32>,
    pub col_breaks: BTreeSet<u32>,
    pub gridlines: bool,
    pub headings: bool,
    /// Pages go across the sheet first, then down.
    pub across: bool,
    pub center_x: bool,
    pub center_y: bool,
    pub black_white: bool,
    /// Cells only: no pictures, charts and lines.
    pub draft: bool,
    pub comments: PrintComments,
    pub errors: PrintErrors,
    /// The number of the first page; `None` counts from 1.
    pub first_page: Option<i32>,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup {
            paper: Paper::default(),
            landscape: false,
            margins: Margins::default(),
            scale: 100,
            fit: Fit::default(),
            header: HeaderFooter::default(),
            row_breaks: BTreeSet::new(),
            col_breaks: BTreeSet::new(),
            gridlines: false,
            headings: false,
            across: false,
            center_x: false,
            center_y: false,
            black_white: false,
            draft: false,
            comments: PrintComments::None,
            errors: PrintErrors::Shown,
            first_page: None,
        }
    }
}

impl PageSetup {
    pub fn breaks(&self, axis: Axis) -> &BTreeSet<u32> {
        match axis {
            Axis::Rows => &self.row_breaks,
            Axis::Cols => &self.col_breaks,
        }
    }

    pub fn breaks_mut(&mut self, axis: Axis) -> &mut BTreeSet<u32> {
        match axis {
            Axis::Rows => &mut self.row_breaks,
            Axis::Cols => &mut self.col_breaks,
        }
    }

    /// Width and height of the page in points, turned as it is printed.
    pub fn page_size(&self) -> (f64, f64) {
        let (w, h) = self.paper.size();
        if self.landscape { (h, w) } else { (w, h) }
    }

    pub(crate) fn is_valid(&self) -> bool {
        let m = &self.margins;
        let all = [m.left, m.right, m.top, m.bottom, m.header, m.footer];
        let breaks = |set: &BTreeSet<u32>, limit| {
            set.len() <= MAX_BREAKS && set.iter().all(|b| (1..limit).contains(b))
        };
        all.iter().all(|v| (0.0..=MAX_MARGIN).contains(v))
            && (MIN_PRINT_SCALE..=MAX_PRINT_SCALE).contains(&self.scale)
            && self.paper.is_valid()
            && breaks(&self.row_breaks, MAX_ROWS)
            && breaks(&self.col_breaks, MAX_COLS)
    }

    /// Moves the breaks with their rows or columns. One right above a line
    /// that is deleted goes with it, as in Excel.
    pub(crate) fn shift_breaks(&mut self, axis: Axis, at: u32, count: u32, insert: bool) {
        let set = self.breaks_mut(axis);
        if set.last().is_none_or(|b| *b < at) {
            return;
        }
        let end = at.saturating_add(count);
        *set = set
            .iter()
            .filter_map(|&b| match insert {
                _ if b < at => Some(b),
                true => Some(b + count).filter(|b| *b < axis.limit()),
                false if b < end => None,
                false => Some(b - count).filter(|b| *b > 0),
            })
            .collect();
    }
}

/// Inches. A header stands inside the top margin, `header` from the edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
    pub header: f64,
    pub footer: f64,
}

pub const MAX_MARGIN: f64 = 49.0;

impl Margins {
    pub const NORMAL: Margins = Margins::of(0.7, 0.75, 0.3);
    pub const WIDE: Margins = Margins::of(1.0, 1.0, 0.5);
    pub const NARROW: Margins = Margins::of(0.25, 0.75, 0.3);

    const fn of(side: f64, end: f64, header: f64) -> Margins {
        Margins {
            left: side,
            right: side,
            top: end,
            bottom: end,
            header,
            footer: header,
        }
    }
}

impl Default for Margins {
    fn default() -> Self {
        Margins::NORMAL
    }
}

/// Makes the sheet as small as needed for so many pages; 0 is any number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub on: bool,
    pub wide: u16,
    pub tall: u16,
}

impl Default for Fit {
    fn default() -> Self {
        Fit {
            on: false,
            wide: 1,
            tall: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PrintComments {
    #[default]
    None,
    /// On pages of their own after the sheet.
    AtEnd,
    /// Where they stand on the screen.
    InPlace,
}

/// What stands for a cell with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PrintErrors {
    #[default]
    Shown,
    Blank,
    /// `--`
    Dash,
    /// `#N/A`
    NotAvailable,
}

/// A paper size by its number in Windows and in the files of Office.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Paper {
    /// 0: the file says nothing.
    pub code: u16,
    /// Points, for a size that has no number.
    pub own: Option<(f64, f64)>,
}

/// Millimetres to points.
const fn mm(w: f64, h: f64) -> (f64, f64) {
    (w * 72.0 / 25.4, h * 72.0 / 25.4)
}

const fn inch(w: f64, h: f64) -> (f64, f64) {
    (w * 72.0, h * 72.0)
}

/// Number, name and size of the usual papers, upright.
#[rustfmt::skip]
const PAPERS: [(u16, &str, (f64, f64)); 43] = [
    (1, "Letter", inch(8.5, 11.0)),
    (2, "Letter Small", inch(8.5, 11.0)),
    (3, "Tabloid", inch(11.0, 17.0)),
    (4, "Ledger", inch(17.0, 11.0)),
    (5, "Legal", inch(8.5, 14.0)),
    (6, "Statement", inch(5.5, 8.5)),
    (7, "Executive", inch(7.25, 10.5)),
    (8, "A3", mm(297.0, 420.0)),
    (9, "A4", mm(210.0, 297.0)),
    (10, "A4 Small", mm(210.0, 297.0)),
    (11, "A5", mm(148.0, 210.0)),
    (12, "B4 (JIS)", mm(257.0, 364.0)),
    (13, "B5 (JIS)", mm(182.0, 257.0)),
    (14, "Folio", inch(8.5, 13.0)),
    (15, "Quarto", mm(215.0, 275.0)),
    (16, "10 x 14 in", inch(10.0, 14.0)),
    (17, "11 x 17 in", inch(11.0, 17.0)),
    (18, "Note", inch(8.5, 11.0)),
    (19, "Envelope #9", inch(3.875, 8.875)),
    (20, "Envelope #10", inch(4.125, 9.5)),
    (21, "Envelope #11", inch(4.5, 10.375)),
    (22, "Envelope #12", inch(4.75, 11.0)),
    (23, "Envelope #14", inch(5.0, 11.5)),
    (27, "Envelope DL", mm(110.0, 220.0)),
    (28, "Envelope C5", mm(162.0, 229.0)),
    (29, "Envelope C3", mm(324.0, 458.0)),
    (30, "Envelope C4", mm(229.0, 324.0)),
    (31, "Envelope C6", mm(114.0, 162.0)),
    (33, "Envelope B4", mm(250.0, 353.0)),
    (34, "Envelope B5", mm(176.0, 250.0)),
    (35, "Envelope B6", mm(176.0, 125.0)),
    (37, "Envelope Monarch", inch(3.875, 7.5)),
    (39, "US Fanfold", inch(14.875, 11.0)),
    (40, "German Fanfold", inch(8.5, 12.0)),
    (41, "German Legal Fanfold", inch(8.5, 13.0)),
    (42, "B4", mm(250.0, 353.0)),
    (43, "Japanese Postcard", mm(100.0, 148.0)),
    (66, "A2", mm(420.0, 594.0)),
    (69, "Double Japanese Postcard", mm(200.0, 148.0)),
    (70, "A6", mm(105.0, 148.0)),
    (88, "B6 (JIS)", mm(128.0, 182.0)),
    (93, "PRC 16K", mm(146.0, 215.0)),
    (94, "PRC 32K", mm(97.0, 151.0)),
];

impl Paper {
    pub const LETTER: Paper = Paper::numbered(1);
    pub const A4: Paper = Paper::numbered(9);

    pub const fn numbered(code: u16) -> Paper {
        Paper { code, own: None }
    }

    /// The papers most people have, for a menu.
    pub fn usual() -> [Paper; 9] {
        [9, 11, 8, 1, 5, 7, 3, 13, 12].map(Paper::numbered)
    }

    pub fn all() -> impl Iterator<Item = Paper> {
        PAPERS.iter().map(|p| Paper::numbered(p.0))
    }

    /// Points, upright. Without a number it is A4, which most of the world
    /// uses.
    pub fn size(&self) -> (f64, f64) {
        if let Some(own) = self.own {
            return own;
        }
        let known = PAPERS.iter().find(|p| p.0 == self.code);
        known.map_or(mm(210.0, 297.0), |p| p.2)
    }

    pub fn name(&self) -> &'static str {
        if self.own.is_some() {
            return "Custom";
        }
        let code = if self.code == 0 { 9 } else { self.code };
        let known = PAPERS.iter().find(|p| p.0 == code);
        known.map_or("Other", |p| p.1)
    }

    fn is_valid(&self) -> bool {
        let fits = |v: f64| (1.0..=20_000.0).contains(&v);
        self.own.is_none_or(|(w, h)| fits(w) && fits(h))
    }
}

/// The headers and footers of a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderFooter {
    /// On every page, or on odd ones only when `even` is there.
    pub odd: HeaderTexts,
    pub even: Option<HeaderTexts>,
    pub first: Option<HeaderTexts>,
    /// Gets smaller and larger with the sheet.
    pub scale_with_sheet: bool,
    /// Stands between the margins of the page, not at fixed ones.
    pub align_with_margins: bool,
    pub pictures: BTreeMap<PicturePlace, HeaderPicture>,
}

impl Default for HeaderFooter {
    fn default() -> Self {
        HeaderFooter {
            odd: HeaderTexts::default(),
            even: None,
            first: None,
            scale_with_sheet: true,
            align_with_margins: true,
            pictures: BTreeMap::new(),
        }
    }
}

impl HeaderFooter {
    /// The texts of the page `index`, counted from 0, with number `number`.
    pub fn on_page(&self, index: usize, number: i64) -> (&HeaderTexts, super::header::Pages) {
        use super::header::Pages;
        match (&self.first, &self.even) {
            (Some(first), _) if index == 0 => (first, Pages::First),
            (_, Some(even)) if number.rem_euclid(2) == 0 => (even, Pages::Even),
            _ => (&self.odd, Pages::Odd),
        }
    }
}

/// Header and footer with Excel's codes, such as `&LReport&RPage &P`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HeaderTexts {
    pub header: String,
    pub footer: String,
}

impl HeaderTexts {
    /// Whether Excel takes texts of this length.
    pub fn fits(&self) -> bool {
        let short = |t: &str| t.encode_utf16().count() <= MAX_HEADER;
        short(&self.header) && short(&self.footer)
    }
}

/// What `&G` stands for in one place.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderPicture {
    pub name: String,
    pub data: Arc<[u8]>,
    /// Points.
    pub width: f64,
    pub height: f64,
}

/// How a sheet is shown. It has no effect on paper.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub view: SheetViewKind,
    pub gridlines: bool,
    pub headings: bool,
    /// Formulas instead of their results.
    pub formulas: bool,
    /// Percent.
    pub zoom: u16,
    /// The file of a picture that fills the sheet behind the cells.
    pub background: Option<Arc<[u8]>>,
    /// Frozen rows and columns go before it.
    pub split: Option<Split>,
}

/// Bars across the window; each part they make scrolls on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Split {
    /// From the headings to the bars, in twentieths of a point; 0 for no bar.
    pub x: u32,
    pub y: u32,
    /// The top left cells of the first part and of the last.
    pub first: CellRef,
    pub rest: CellRef,
}

/// Where the user was on a sheet when it was saved. To look around is no
/// change of the workbook.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Spot {
    pub active: CellRef,
    /// The selected areas, the one with the active cell first; empty when
    /// only that cell is selected.
    pub areas: Vec<CellRange>,
    /// The first cell that shows, after the frozen ones. A [`Split`] has its
    /// own.
    pub corner: CellRef,
    /// The sheet that was open. When none says so it is the first one.
    pub open: bool,
    /// What is typed goes to every sheet that is selected, in Office.
    pub selected: bool,
}

impl Default for Screen {
    fn default() -> Self {
        Screen {
            view: SheetViewKind::Normal,
            gridlines: true,
            headings: true,
            formulas: false,
            zoom: 100,
            background: None,
            split: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SheetViewKind {
    #[default]
    Normal,
    PageBreaks,
    PageLayout,
}

/// Rows and columns that every page repeats, as first and last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PrintTitles {
    pub rows: Option<(u32, u32)>,
    pub cols: Option<(u32, u32)>,
}

impl Workbook {
    fn sheet_name(&self, sheet: usize, name: &str) -> Option<&DefinedName> {
        self.names
            .iter()
            .find(|n| n.sheet == Some(sheet) && n.name.eq_ignore_ascii_case(name))
    }

    /// The ranges to print, each on pages of its own. Empty: all that is on
    /// the sheet. `None` if the area is a formula and not a list of ranges.
    pub fn print_area(&self, sheet: usize) -> Option<Vec<CellRange>> {
        let Some(name) = self.sheet_name(sheet, PRINT_AREA) else {
            return Some(Vec::new());
        };
        let parts = split_list(&name.formula).into_iter().map(|p| {
            Some(match reference(p)? {
                Reference::Cells(r) => r,
                Reference::Rows(top, bottom) => CellRange {
                    top,
                    bottom,
                    left: 0,
                    right: MAX_COLS - 1,
                },
                Reference::Cols(left, right) => CellRange {
                    left,
                    right,
                    top: 0,
                    bottom: MAX_ROWS - 1,
                },
            })
        });
        parts.collect()
    }

    pub fn print_titles(&self, sheet: usize) -> PrintTitles {
        let mut titles = PrintTitles::default();
        let name = self.sheet_name(sheet, PRINT_TITLES);
        for part in name.map(|n| split_list(&n.formula)).unwrap_or_default() {
            match reference(part) {
                Some(Reference::Rows(a, b)) => titles.rows = Some((a, b)),
                Some(Reference::Cols(a, b)) => titles.cols = Some((a, b)),
                _ => {}
            }
        }
        titles
    }

    /// The names of the workbook with this print area; an empty one takes
    /// it away.
    pub fn with_print_area(&self, sheet: usize, area: &[CellRange]) -> Vec<DefinedName> {
        let cell = |row: u32, col: u32| format!("${}${}", letters(col), row + 1);
        let text = |r: &CellRange| match r.is_cell() {
            true => cell(r.top, r.left),
            false => format!("{}:{}", cell(r.top, r.left), cell(r.bottom, r.right)),
        };
        self.with_name(sheet, PRINT_AREA, area.iter().map(text).collect())
    }

    /// The names of the workbook with these titles.
    pub fn with_print_titles(&self, sheet: usize, titles: PrintTitles) -> Vec<DefinedName> {
        let cols = titles.cols;
        let cols = cols.map(|(a, b)| format!("${}:${}", letters(a), letters(b)));
        let rows = titles.rows.map(|(a, b)| format!("${}:${}", a + 1, b + 1));
        self.with_name(sheet, PRINT_TITLES, cols.into_iter().chain(rows).collect())
    }

    fn with_name(&self, sheet: usize, name: &str, refs: Vec<String>) -> Vec<DefinedName> {
        let mut names = self.names.clone();
        let place = names
            .iter()
            .position(|n| n.sheet == Some(sheet) && n.name.eq_ignore_ascii_case(name));
        let host = self.sheets.get(sheet).filter(|_| !refs.is_empty());
        let Some(host) = host else {
            place.map(|i| names.remove(i));
            return names;
        };
        // Quotes are always allowed.
        let host = format!("'{}'!", host.name.replace('\'', "''"));
        let list: Vec<String> = refs.iter().map(|r| format!("{host}{r}")).collect();
        let formula = list.join(",");
        match place {
            Some(i) => names[i].formula = formula,
            None => names.push(DefinedName {
                name: name.to_owned(),
                sheet: Some(sheet),
                formula,
                hidden: false,
            }),
        }
        names
    }
}

fn letters(mut col: u32) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.reverse();
    out.into_iter().map(char::from).collect()
}

/// Splits `'a,b'!$A$1,X!$2:$3` at the commas outside of quotes.
fn split_list(text: &str) -> Vec<&str> {
    let mut quoted = false;
    let mut out = Vec::new();
    let text = text.trim();
    let text = text
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .unwrap_or(text);
    let mut start = 0;
    for (i, c) in text.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ',' if !quoted => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

enum Reference {
    Cells(CellRange),
    Rows(u32, u32),
    Cols(u32, u32),
}

/// A plain reference, its sheet left out of account.
fn reference(text: &str) -> Option<Reference> {
    let text = text.trim();
    let text = text.rsplit_once('!').map_or(text, |(_, r)| r);
    let (a, b) = text.split_once(':').unwrap_or((text, text));
    let (a, b) = (half(a)?, half(b)?);
    Some(match (a, b) {
        ((Some(c), Some(r)), (Some(d), Some(s))) => Reference::Cells(CellRange {
            top: r.min(s),
            left: c.min(d),
            bottom: r.max(s),
            right: c.max(d),
        }),
        ((None, Some(r)), (None, Some(s))) if text.contains(':') => {
            Reference::Rows(r.min(s), r.max(s))
        }
        ((Some(c), None), (Some(d), None)) if text.contains(':') => {
            Reference::Cols(c.min(d), c.max(d))
        }
        _ => return None,
    })
}

/// Column and row of `$AB$12`, `$AB` or `$12`.
fn half(text: &str) -> Option<(Option<u32>, Option<u32>)> {
    let text = text.trim();
    let text = text.strip_prefix('$').unwrap_or(text);
    let end = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (col, row) = text.split_at(end);
    let row = match end {
        0 => row,
        _ => row.strip_prefix('$').unwrap_or(row),
    };
    let col = match col {
        "" => None,
        _ if col.len() > 3 => return None,
        _ => {
            let n = col.bytes().fold(0, |n, b| {
                n * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1
            });
            Some(Some(n - 1).filter(|n| *n < MAX_COLS)?)
        }
    };
    let row = match row {
        "" => None,
        _ if !row.bytes().all(|b| b.is_ascii_digit()) => return None,
        _ => {
            let n = row.parse::<u32>().ok()?;
            Some(n.checked_sub(1).filter(|n| *n < MAX_ROWS)?)
        }
    };
    (col.is_some() || row.is_some()).then_some((col, row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Sheet;

    fn book() -> Workbook {
        let sheet = |name: &str| Sheet {
            name: name.into(),
            ..Sheet::default()
        };
        Workbook {
            sheets: vec![sheet("One"), sheet("It's, आय")],
            ..Workbook::default()
        }
    }

    fn range(top: u32, left: u32, bottom: u32, right: u32) -> CellRange {
        CellRange {
            top,
            left,
            bottom,
            right,
        }
    }

    #[test]
    fn print_area_and_titles_are_names_as_excel_writes_them() {
        let mut b = book();
        let area = [range(0, 0, 49, 7), range(59, 0, 69, 27)];
        b.names = b.with_print_area(1, &area);
        assert_eq!(b.names[0].name, "_xlnm.Print_Area");
        assert_eq!(
            b.names[0].formula,
            "'It''s, आय'!$A$1:$H$50,'It''s, आय'!$A$60:$AB$70"
        );
        assert_eq!(b.print_area(1).unwrap(), area);
        assert_eq!(b.print_area(0).unwrap(), []);
        let titles = PrintTitles {
            rows: Some((0, 1)),
            cols: Some((0, 0)),
        };
        b.names = b.with_print_titles(1, titles);
        assert_eq!(b.names[1].formula, "'It''s, आय'!$A:$A,'It''s, आय'!$1:$2");
        assert_eq!(b.print_titles(1), titles);
        assert_eq!(b.print_titles(0), PrintTitles::default());
        b.names = b.with_print_area(1, &[]);
        b.names = b.with_print_titles(1, PrintTitles::default());
        assert!(b.names.is_empty());
    }

    #[test]
    fn an_area_that_is_a_formula_is_told_apart() {
        let mut b = book();
        let mut area = |formula: &str| {
            b.names = vec![DefinedName {
                name: PRINT_AREA.into(),
                sheet: Some(0),
                formula: formula.into(),
                hidden: false,
            }];
            b.print_area(0)
        };
        assert_eq!(area("OFFSET(One!$A$1,0,0,5,5)"), None);
        assert_eq!(area("One!#REF!"), None);
        assert_eq!(area("One!$C$4").unwrap(), [range(3, 2, 3, 2)]);
        assert_eq!(area("One!$B:$C").unwrap(), [range(0, 1, MAX_ROWS - 1, 2)]);
        assert_eq!(area("One!$XFE$1"), None);
    }

    // Seen in Excel 16 through its object model.
    #[test]
    fn breaks_move_with_their_rows() {
        let mut p = PageSetup {
            row_breaks: [4, 5, 6, 11].into(),
            ..Default::default()
        };
        p.shift_breaks(Axis::Rows, 4, 2, false);
        assert_eq!(p.row_breaks, [4, 9].into());
        let mut p = PageSetup {
            row_breaks: [9].into(),
            ..Default::default()
        };
        p.shift_breaks(Axis::Rows, 9, 1, true);
        assert_eq!(p.row_breaks, [10].into());
        p.shift_breaks(Axis::Rows, 10, 1, false);
        assert!(p.row_breaks.is_empty());
        p.col_breaks = [MAX_COLS - 1].into();
        p.shift_breaks(Axis::Cols, 0, 1, true);
        assert!(p.col_breaks.is_empty());
    }

    #[test]
    fn papers_have_their_sizes() {
        let (w, h) = Paper::default().size();
        assert!((w - 595.28).abs() < 0.01 && (h - 841.89).abs() < 0.01);
        assert_eq!(Paper::LETTER.size(), (612.0, 792.0));
        assert_eq!(Paper::default().name(), "A4");
        assert_eq!(Paper::numbered(8).name(), "A3");
        assert!(Paper::usual().iter().all(|p| p.name() != "Other"));
    }
}
