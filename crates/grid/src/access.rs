//! What makes a workbook hard to use for some people, and how to mend it.

use std::collections::BTreeMap;
use std::sync::Arc;

use ed_model::sheet::{Cell, CellRef, CellValue, DrawingKind, Sheet, Style, StyleId};
use gpui::Context;

use crate::book::{Book, BookError};
use crate::nav::{Rect, has_content};
use crate::objects_edit::corner_of;
use crate::view::{SheetView, short_message};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccessKind {
    /// A picture, chart or shape without a description.
    NoDescription,
    /// A table that does not say what its columns are.
    NoHeaderRow,
    /// Text too much like what is behind it.
    HardToRead,
    /// Numbers below zero that only a red color tells from the others.
    OnlyRed,
    MergedCells,
    /// A sheet that is still called Sheet1.
    SheetName,
    /// A link that shows its address and not where it goes.
    LinkText,
}

/// What a finding is about.
#[derive(Clone, Debug, PartialEq)]
pub enum AccessPlace {
    /// By its place among the objects of the sheet.
    Object(usize),
    Cells(Arc<[Rect]>),
    Sheet,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccessFinding {
    pub kind: AccessKind,
    pub sheet: usize,
    pub place: AccessPlace,
    /// What the user knows it by.
    pub text: String,
}

/// Large text may be a little fainter.
const CONTRAST: [f64; 2] = [4.5, 3.0];
const LARGE: f64 = 18.0;
const LARGE_BOLD: f64 = 14.0;

fn luminance(rgb: u32) -> f64 {
    let part = |shift: u32| {
        let c = f64::from((rgb >> shift) & 0xFF) / 255.0;
        match c <= 0.040_45 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

/// 1 to 21, as the guidelines for the web count it.
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn behind(s: &Style) -> u32 {
    s.fill_color.unwrap_or(0xFF_FFFF)
}

fn hard_to_read(s: &Style, normal: f64) -> bool {
    // A pattern has two colors; one cannot say which one is behind a letter.
    if s.pattern.is_some() || (s.font_color.is_none() && s.fill_color.is_none()) {
        return false;
    }
    let size = s.font_size.unwrap_or(normal);
    let large = size >= LARGE || (s.bold && size >= LARGE_BOLD);
    contrast(s.font_color.unwrap_or(0), behind(s)) + 0.01 < CONTRAST[usize::from(large)]
}

/// Black, or white where that is easier to see. `None`: black without saying
/// so.
fn clear_color(fill: Option<u32>) -> Option<u32> {
    let back = fill?;
    let white = contrast(0xFF_FFFF, back) > contrast(0, back);
    white.then_some(0xFF_FFFF)
}

/// Where the code for numbers below zero gets its minus sign, if nothing but
/// red tells them from the others.
fn red_only(code: &str) -> Option<usize> {
    let mut quoted = false;
    let mut start = None;
    let mut end = code.len();
    let mut skip = false;
    for (i, c) in code.char_indices() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c {
            '\\' | '_' | '*' if !quoted => skip = true,
            '"' => quoted = !quoted,
            ';' if !quoted && start.is_none() => start = Some(i + 1),
            ';' if !quoted => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    let start = start?;
    let part = &code[start..end];
    let mut at = 0;
    let mut red = false;
    while let Some(rest) = part[at..].strip_prefix('[') {
        let close = rest.find(']')?;
        red |= rest[..close].eq_ignore_ascii_case("red");
        at += close + 2;
    }
    let digits = part[at..].contains(['0', '#', '?']);
    let told = part[at..].contains(['-', '(', '"', '\u{2212}']);
    (red && digits && !told).then_some(start + at)
}

/// `Sheet1`, as new sheets are called.
fn is_default_name(name: &str) -> bool {
    let number = name.strip_prefix("Sheet");
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Cells in reading order as few rectangles.
#[derive(Default)]
struct Areas {
    done: Vec<Rect>,
    /// Those that reach the row before the last or the last one, by their
    /// left and right column.
    open: BTreeMap<(u32, u32), Rect>,
    run: Option<Rect>,
    count: usize,
}

impl Areas {
    fn add(&mut self, at: CellRef) {
        self.count += 1;
        match &mut self.run {
            Some(r) if r.bottom == at.row && r.right + 1 == at.col => r.right = at.col,
            _ => {
                self.end_run();
                self.run = Some(Rect::cell(at));
            }
        }
    }

    fn end_run(&mut self) {
        let Some(run) = self.run.take() else { return };
        let columns = (run.left, run.right);
        match self.open.get_mut(&columns) {
            Some(r) if r.bottom + 1 == run.top => r.bottom = run.bottom,
            _ => self.done.extend(self.open.insert(columns, run)),
        }
    }

    fn finish(mut self) -> (Arc<[Rect]>, usize) {
        self.end_run();
        self.done.extend(self.open.into_values());
        self.done.sort_by_key(|r| (r.top, r.left));
        (self.done.into(), self.count)
    }
}

/// `B2:B40`, `B2, D4 and 12 more`
fn names(areas: &[Rect]) -> String {
    const SHOWN: usize = 3;
    let shown: Vec<String> = areas.iter().take(SHOWN).map(Rect::name).collect();
    let shown = shown.join(", ");
    match areas.len().saturating_sub(SHOWN) {
        0 => shown,
        n => format!("{shown} and {n} more"),
    }
}

impl Book {
    /// All that could be mended in the sheets that show.
    pub fn access_findings(&self) -> Vec<AccessFinding> {
        let wb = self.workbook();
        let normal = self.default_font().1;
        let is = |f: &dyn Fn(&Style) -> bool| -> Vec<bool> { wb.styles.iter().map(f).collect() };
        let dim = is(&|s| hard_to_read(s, normal));
        let red = is(&|s| red_only(&s.number_format).is_some());
        let some = dim.contains(&true) || red.contains(&true);
        let mut found = Vec::new();
        for (sheet, s) in wb.sheets.iter().enumerate() {
            if s.tab.is_shown() {
                self.find_in_objects(sheet, s, &mut found);
                if some {
                    find_in_cells(sheet, s, &dim, &red, &mut found);
                }
            }
        }
        found.sort_by_key(|f| (f.kind, f.sheet));
        found
    }

    fn find_in_objects(&self, sheet: usize, s: &Sheet, found: &mut Vec<AccessFinding>) {
        let mut add = |kind, place, text| {
            found.push(AccessFinding {
                kind,
                sheet,
                place,
                text,
            });
        };
        for (i, d) in s.drawings.iter().enumerate() {
            // The words in a shape are read aloud.
            let says = matches!(&d.kind, DrawingKind::Shape(p) if p.xml.contains("<a:t>"));
            if !d.hidden && d.description.trim().is_empty() && !says {
                let place = AccessPlace::Object(i);
                add(AccessKind::NoDescription, place, d.name.clone());
            }
        }
        for t in s.tables.iter().filter(|t| !t.header) {
            let place = AccessPlace::Cells([t.range.into()].into());
            add(AccessKind::NoHeaderRow, place, t.name.clone());
        }
        for m in &s.merges {
            let r = Rect::from(*m);
            let place = AccessPlace::Cells([r].into());
            add(AccessKind::MergedCells, place, r.name());
        }
        let used = !s.cells.is_empty() || !s.drawings.is_empty();
        if used && is_default_name(&s.name) {
            add(AccessKind::SheetName, AccessPlace::Sheet, s.name.clone());
        }
        for l in &s.links {
            let at = Rect::from(l.range).top_left();
            if let Some(c) = s.cells.get(&at)
                && let CellValue::Text(t) = &c.value
                && c.formula.is_none()
                && t.contains("://")
                && !t.trim().contains(char::is_whitespace)
            {
                let place = AccessPlace::Cells([Rect::cell(at)].into());
                add(AccessKind::LinkText, place, t.clone());
            }
        }
    }

    /// Mends one finding. `text` is what the user wrote, for the kinds that
    /// ask for something.
    pub fn fix_access(&mut self, f: &AccessFinding, text: &str) -> Result<(), BookError> {
        let sheet = f.sheet;
        let text = text.trim();
        let none: &[Rect] = &[];
        let areas = match &f.place {
            AccessPlace::Cells(areas) => &areas[..],
            _ => none,
        };
        match f.kind {
            AccessKind::NoDescription => {
                let AccessPlace::Object(i) = f.place else {
                    return Ok(());
                };
                let mut list = self.drawings(sheet).to_vec();
                if let Some(d) = list.get_mut(i) {
                    d.description = text.to_owned();
                }
                self.set_drawings("Alt text", sheet, list)
            }
            AccessKind::NoHeaderRow => {
                let tables = self.sheet(sheet).into_iter().flat_map(|s| &s.tables);
                let mut same = tables.filter(|t| areas.contains(&t.range.into()));
                match same.next().map(|t| t.id) {
                    Some(id) => self.show_header(sheet, id, true),
                    None => Ok(()),
                }
            }
            AccessKind::HardToRead => self.format_ranges(sheet, areas, "Font color", |s| {
                s.font_color = clear_color(s.fill_color);
            }),
            AccessKind::OnlyRed => self.format_ranges(sheet, areas, "Number format", |s| {
                if let Some(at) = red_only(&s.number_format) {
                    s.number_format.insert(at, '-');
                }
            }),
            AccessKind::MergedCells => match areas.first() {
                Some(r) => self.unmerge(sheet, *r),
                None => Ok(()),
            },
            AccessKind::SheetName => Ok(self.rename_sheet(sheet, text)?),
            AccessKind::LinkText => match areas.first() {
                Some(r) => self.enter(sheet, r.top_left(), text),
                None => Ok(()),
            },
        }
    }

    /// Mends all of a kind that needs no words, as one undo step.
    pub fn fix_all_access(&mut self, kind: AccessKind) -> Result<(), BookError> {
        let found = self.access_findings();
        self.as_one("Accessibility", |book| {
            let these = found.iter().filter(|f| f.kind == kind);
            these.into_iter().try_for_each(|f| book.fix_access(f, ""))
        })
    }
}

fn find_in_cells(
    sheet: usize,
    s: &Sheet,
    dim: &[bool],
    red: &[bool],
    found: &mut Vec<AccessFinding>,
) {
    let mut hard: BTreeMap<u32, Areas> = BTreeMap::new();
    let mut only: BTreeMap<u32, Areas> = BTreeMap::new();
    let on = |list: &[bool], c: &Cell| {
        let StyleId(id) = c.style;
        list.get(id as usize).copied().unwrap_or(false)
    };
    for (at, c) in &s.cells {
        if !has_content(c) {
            continue;
        }
        if on(dim, c) {
            hard.entry(c.style.0).or_default().add(*at);
        }
        if on(red, c) && matches!(c.value, CellValue::Number(_)) {
            only.entry(c.style.0).or_default().add(*at);
        }
    }
    for (kind, list) in [(AccessKind::HardToRead, hard), (AccessKind::OnlyRed, only)] {
        for areas in list.into_values() {
            let (areas, _) = areas.finish();
            found.push(AccessFinding {
                kind,
                sheet,
                text: names(&areas),
                place: AccessPlace::Cells(areas),
            });
        }
    }
}

impl SheetView {
    /// Shows what a finding is about.
    pub fn go_to_finding(&mut self, f: &AccessFinding, cx: &mut Context<Self>) {
        self.set_sheet(f.sheet, cx);
        if self.sheet != f.sheet {
            return;
        }
        match &f.place {
            AccessPlace::Object(i) if self.finish_edit(cx) => {
                let drawing = self.book.drawings(f.sheet).get(*i);
                if let Some(corner) = drawing.map(|d| corner_of(&d.anchor)) {
                    self.choose(vec![*i]);
                    self.scroll_to(corner.cell);
                }
                self.done(cx);
            }
            AccessPlace::Cells(areas) => {
                if let Some(first) = areas.first() {
                    self.select(*first, cx);
                }
            }
            _ => {}
        }
    }

    pub fn fix_finding(&mut self, f: &AccessFinding, text: &str, cx: &mut Context<Self>) -> bool {
        self.mend(cx, |book| book.fix_access(f, text))
    }

    pub fn fix_findings(&mut self, kind: AccessKind, cx: &mut Context<Self>) -> bool {
        self.mend(cx, |book| book.fix_all_access(kind))
    }

    fn mend(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book) -> Result<(), BookError>,
    ) -> bool {
        if !self.finish_edit(cx) {
            return false;
        }
        let done = f(&mut self.book);
        if let Err(e) = &done {
            self.warn(short_message(e), cx);
        }
        self.after_book_change(cx);
        self.done(cx);
        done.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    #[test]
    fn contrast_is_that_of_the_guidelines() {
        // Known pairs of the Web Content Accessibility Guidelines.
        assert!((contrast(0, 0xFF_FFFF) - 21.0).abs() < 0.01);
        assert!((contrast(0x77_7777, 0xFF_FFFF) - 4.48).abs() < 0.01);
        assert!((contrast(0xFF_0000, 0xFF_FFFF) - 4.0).abs() < 0.01);
        assert_eq!(clear_color(Some(0x1F_4E78)), Some(0xFF_FFFF));
        assert_eq!(clear_color(Some(0xFF_FF00)), None);
        assert_eq!(clear_color(None), None);
    }

    #[test]
    fn red_alone_is_no_minus() {
        assert_eq!(red_only("0.00;[Red]0.00"), Some(10));
        assert_eq!(red_only("#,##0;[Red]#,##0;0"), Some(11));
        assert_eq!(red_only("0.00;[Red]-0.00"), None);
        assert_eq!(red_only("0.00_);[Red](0.00)"), None);
        assert_eq!(red_only("0.00;0.00"), None);
        assert_eq!(red_only("0.00"), None);
        assert_eq!(red_only("\"a;b\"0"), None);
        assert_eq!(red_only("0;[Red"), None);
        assert_eq!(red_only(""), None);
    }

    #[test]
    fn cells_are_few_areas() {
        let mut areas = Areas::default();
        for row in 0..1000 {
            areas.add(at(row, 2));
            areas.add(at(row, 3));
        }
        areas.add(at(1005, 2));
        let (list, count) = areas.finish();
        assert_eq!(count, 2001);
        assert_eq!(
            list[..],
            [
                Rect::spanning(at(0, 2), at(999, 3)),
                Rect::cell(at(1005, 2)),
            ]
        );
        assert_eq!(names(&list), "C1:D1000, C1006");
    }

    #[test]
    fn findings_are_mended() {
        let mut b = Book::new();
        b.enter(0, at(0, 0), "faint").unwrap();
        b.enter(0, at(1, 0), "-5").unwrap();
        b.format_range(0, Rect::cell(at(0, 0)), "x", |s| {
            s.font_color = Some(0xDD_DDDD);
        })
        .unwrap();
        b.format_range(0, Rect::cell(at(1, 0)), "x", |s| {
            s.number_format = "0;[Red]0".into();
        })
        .unwrap();
        b.merge(
            0,
            Rect::spanning(at(3, 0), at(3, 2)),
            crate::shape::Merge::One,
        )
        .unwrap();
        let kinds = |b: &Book| -> Vec<_> {
            let found = b.access_findings().into_iter();
            found.map(|f| (f.kind, f.text)).collect()
        };
        let of = |kind, text: &str| (kind, text.to_owned());
        assert_eq!(
            kinds(&b),
            [
                of(AccessKind::HardToRead, "A1"),
                of(AccessKind::OnlyRed, "A2"),
                of(AccessKind::MergedCells, "A4:C4"),
                of(AccessKind::SheetName, "Sheet1"),
            ]
        );
        for f in b.access_findings() {
            let text = match f.kind {
                AccessKind::SheetName => "बिक्री",
                _ => "",
            };
            b.fix_access(&f, text).unwrap();
        }
        assert_eq!(kinds(&b), []);
        assert_eq!(b.sheet(0).unwrap().name, "बिक्री");
        assert_eq!(b.cell_style(0, at(1, 0)).number_format, "0;[Red]-0");
        for _ in 0..4 {
            b.undo();
        }
        assert_eq!(kinds(&b).len(), 4);
        let steps = b.steps();
        b.fix_all_access(AccessKind::MergedCells).unwrap();
        assert_eq!((kinds(&b).len(), b.steps()), (3, steps + 1));
    }
}
