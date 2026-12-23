//! The page setup of the sheet in the view: what the Page Layout tab
//! changes, and its dialogs.

use std::sync::Arc;

use ed_model::sheet::header::{join, split};
use ed_model::sheet::{
    CellRange, HeaderFooter, HeaderTexts, MAX_BREAKS, MAX_MARGIN, Margins, PageSetup, PrintTitles,
    Screen, SheetPart, SheetViewKind,
};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS, SheetOp};
use gpui::{Context, Focusable, SharedString};

use crate::book::{Book, BookError};
use crate::form::{Control, Dialog, Row, checked, text};
use crate::nav::Rect;
use crate::view::{SheetView, short_message};

/// What the view keeps for the page setup.
#[derive(Default)]
pub(crate) struct PageView {
    /// The box of the open dialog that had the caret last.
    pub field: Option<usize>,
}

impl Book {
    /// Changes the page setup of a sheet as one step to undo.
    pub fn set_page_setup(
        &mut self,
        sheet: usize,
        label: &str,
        change: impl FnOnce(&mut PageSetup),
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut page = s.page.clone();
        change(&mut page);
        if page == s.page {
            return Ok(());
        }
        let part = SheetPart::PageSetup(Box::new(page));
        Ok(self.apply(label, &[SheetOp::SetPart { sheet, part }])?)
    }

    pub fn set_screen(
        &mut self,
        sheet: usize,
        label: &str,
        change: impl FnOnce(&mut Screen),
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut screen = s.screen.clone();
        change(&mut screen);
        if screen == s.screen {
            return Ok(());
        }
        let part = SheetPart::Screen(screen);
        Ok(self.apply(label, &[SheetOp::SetPart { sheet, part }])?)
    }

    /// Prints only these cells; with none, all of the sheet.
    pub fn set_print_area(&mut self, sheet: usize, area: &[Rect]) -> Result<(), BookError> {
        let area: Vec<CellRange> = area.iter().map(|r| (*r).into()).collect();
        let names = self.workbook().with_print_area(sheet, &area);
        Ok(self.apply("Print area", &[SheetOp::SetNames(names)])?)
    }

    /// Adds cells to the print area, or grows the one they are beside.
    pub fn add_print_area(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        let area = self.workbook().print_area(sheet).unwrap_or_default();
        let mut area: Vec<Rect> = area.into_iter().map(Rect::from).collect();
        let whole = |a: &Rect| {
            let u = a.union(&r);
            let size = |r: &Rect| u64::from(r.rows()) * u64::from(r.cols());
            // They make one rectangle without cells of neither.
            (!a.intersects(&r) && size(&u) == size(a) + size(&r)) || u == *a || u == r
        };
        match area.iter_mut().find(|a| whole(a)) {
            Some(a) => *a = a.union(&r),
            None => area.push(r),
        }
        self.set_print_area(sheet, &area)
    }

    pub fn set_print_titles(&mut self, sheet: usize, titles: PrintTitles) -> Result<(), BookError> {
        let names = self.workbook().with_print_titles(sheet, titles);
        Ok(self.apply("Print titles", &[SheetOp::SetNames(names)])?)
    }

    /// Starts new pages at a cell: above it and left of it, of whole rows
    /// only above and of whole columns only left. `false`: not at A1.
    pub fn insert_page_break(&mut self, sheet: usize, r: Rect) -> Result<bool, BookError> {
        let row = r.top > 0 && !r.full_cols();
        let col = r.left > 0 && !r.full_rows();
        let page = self.sheet(sheet).map(|s| &s.page);
        let full = page
            .is_some_and(|p| p.row_breaks.len() >= MAX_BREAKS || p.col_breaks.len() >= MAX_BREAKS);
        if !(row || col) || full {
            return Ok(false);
        }
        self.set_page_setup(sheet, "Page break", |p| {
            if row {
                p.row_breaks.insert(r.top);
            }
            if col {
                p.col_breaks.insert(r.left);
            }
        })?;
        Ok(true)
    }

    pub fn has_page_break(&self, sheet: usize, r: Rect) -> bool {
        self.sheet(sheet).is_some_and(|s| {
            s.page.row_breaks.contains(&r.top) || s.page.col_breaks.contains(&r.left)
        })
    }

    /// Takes the breaks above and left of a cell away.
    pub fn remove_page_break(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        self.set_page_setup(sheet, "Remove page break", |p| {
            p.row_breaks.remove(&r.top);
            p.col_breaks.remove(&r.left);
        })
    }
}

impl SheetView {
    pub fn change_page(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut PageSetup),
        cx: &mut Context<Self>,
    ) {
        self.formatting(cx, |book, sheet, _| {
            book.set_page_setup(sheet, label, change)
        });
    }

    pub fn change_screen(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Screen),
        cx: &mut Context<Self>,
    ) {
        self.formatting(cx, |book, sheet, _| book.set_screen(sheet, label, change));
    }

    pub fn page_setup(&self) -> Option<&PageSetup> {
        self.book.sheet(self.sheet).map(|s| &s.page)
    }

    pub fn screen(&self) -> Option<&Screen> {
        self.book.sheet(self.sheet).map(|s| &s.screen)
    }

    /// Shows a sentence above the sheet until the next step.
    pub fn say(&mut self, text: &str, cx: &mut Context<Self>) {
        self.message = Some(text.to_owned());
        cx.notify();
    }

    /// Whether the sheet has a print area, and titles on every page.
    pub fn print_names(&self) -> (bool, bool) {
        let wb = self.book.workbook();
        let area = wb.print_area(self.sheet).is_none_or(|a| !a.is_empty());
        (area, wb.print_titles(self.sheet) != PrintTitles::default())
    }

    /// Whether a break by hand is above or left of the active cell.
    pub fn at_page_break(&self) -> bool {
        self.book.has_page_break(self.sheet, self.rect())
    }

    pub fn print_selection_only(&mut self, add: bool, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, r| match add {
            true => book.add_print_area(sheet, r),
            false => book.set_print_area(sheet, &[r]),
        });
    }

    pub fn clear_print_area(&mut self, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, _| book.set_print_area(sheet, &[]));
    }

    pub fn insert_page_break(&mut self, cx: &mut Context<Self>) {
        let mut done = true;
        self.formatting(cx, |book, sheet, r| {
            done = book.insert_page_break(sheet, r)?;
            Ok(())
        });
        if !done {
            let text = "The first cell always starts a page. Select a cell further down or right";
            self.message = Some(text.into());
            cx.notify();
        }
    }

    pub fn remove_page_break(&mut self, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, r| book.remove_page_break(sheet, r));
    }

    pub fn reset_page_breaks(&mut self, cx: &mut Context<Self>) {
        self.change_page(
            "Reset page breaks",
            |p| {
                p.row_breaks.clear();
                p.col_breaks.clear();
            },
            cx,
        );
    }

    /// Repeats the selected rows or columns on every page.
    pub fn repeat_selection(&mut self, axis: Axis, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, r| {
            let mut titles = book.workbook().print_titles(sheet);
            match axis {
                Axis::Rows => titles.rows = Some((r.top, r.bottom)),
                Axis::Cols => titles.cols = Some((r.left, r.right)),
            }
            book.set_print_titles(sheet, titles)
        });
    }

    pub fn clear_print_titles(&mut self, cx: &mut Context<Self>) {
        let none = PrintTitles::default();
        self.formatting(cx, |book, sheet, _| book.set_print_titles(sheet, none));
    }

    /// Shows a picture behind the cells, or none.
    pub fn set_background(&mut self, picture: Option<Arc<[u8]>>, cx: &mut Context<Self>) {
        self.change_screen("Background", |s| s.background = picture, cx);
    }

    pub fn set_page_view(&mut self, view: SheetViewKind, cx: &mut Context<Self>) {
        self.change_screen("View", |s| s.view = view, cx);
    }

    /// Opens the fields for the rows and columns on every page.
    pub fn open_print_titles(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let titles = self.book.workbook().print_titles(self.sheet);
        let rows = titles.rows.map(|(a, b)| format!("{}:{}", a + 1, b + 1));
        let col = ed_formula::column_name;
        let cols = titles.cols.map(|(a, b)| format!("{}:{}", col(a), col(b)));
        let controls = vec![
            self.new_field(&rows.unwrap_or_default(), "1:2", cx),
            self.new_field(&cols.unwrap_or_default(), "A:A", cx),
        ];
        self.open_form(Titles, controls, cx);
    }

    pub fn open_margins(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let Some(page) = self.page_setup().cloned() else {
            return;
        };
        let mut controls: Vec<Control> = inches(&page.margins)
            .iter()
            .map(|v| {
                let text = ed_formula::number_to_text((v * 254.0).round() / 100.0);
                self.new_field(&text, "", cx)
            })
            .collect();
        controls.push(Control::Check(page.center_x));
        controls.push(Control::Check(page.center_y));
        self.open_form(MarginFields, controls, cx);
    }

    /// Opens the fields for headers and footers.
    pub fn open_header_footer(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let Some(header) = self.page_setup().map(|p| p.header.clone()) else {
            return;
        };
        let none = HeaderTexts::default();
        let sets = [
            &header.odd,
            header.first.as_ref().unwrap_or(&none),
            header.even.as_ref().unwrap_or(&none),
        ];
        let mut controls = Vec::new();
        for (which, set) in sets.into_iter().enumerate() {
            for (end, text) in [&set.header, &set.footer].into_iter().enumerate() {
                for (i, part) in split(text).iter().enumerate() {
                    let hint = match (which, end, i) {
                        (0, 0, _) => ["Left", "Center", "Right"][i],
                        (0, 1, 1) => "Page [Page] of [Pages]",
                        _ => "",
                    };
                    controls.push(self.new_field(&readable(part), hint, cx));
                }
            }
        }
        controls.push(Control::Check(header.first.is_some()));
        controls.push(Control::Check(header.even.is_some()));
        self.paper.field = None;
        self.open_form(Headers, controls, cx);
    }
}

fn inches(m: &Margins) -> [f64; 6] {
    [m.left, m.right, m.top, m.bottom, m.header, m.footer]
}

struct Titles;

/// `2`, `1:2` or `A1:B2`: the lines along one axis.
fn lines(text: &str, axis: Axis) -> Result<Option<(u32, u32)>, String> {
    let text = text.trim().replace('$', "");
    if text.is_empty() {
        return Ok(None);
    }
    let part = |t: &str| -> Option<u32> {
        let split = t.find(|c: char| c.is_ascii_digit()).unwrap_or(t.len());
        let (letters, digits) = t.split_at(split);
        match axis {
            Axis::Rows => {
                let n: u32 = digits.parse().ok()?;
                n.checked_sub(1).filter(|n| *n < MAX_ROWS)
            }
            Axis::Cols => {
                if letters.is_empty() || !letters.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return None;
                }
                let n = letters.bytes().try_fold(0u32, |n, b| {
                    let digit = u32::from(b.to_ascii_uppercase() - b'A') + 1;
                    n.checked_mul(26)?.checked_add(digit)
                })?;
                Some(n - 1).filter(|n| *n < MAX_COLS)
            }
        }
    };
    let (a, b) = text.split_once(':').unwrap_or((&text, &text));
    match (part(a.trim()), part(b.trim())) {
        (Some(a), Some(b)) => Ok(Some((a.min(b), a.max(b)))),
        _ => Err(match axis {
            Axis::Rows => format!("\"{text}\" are no rows. Write them like 1:2"),
            Axis::Cols => format!("\"{text}\" are no columns. Write them like A:B"),
        }),
    }
}

impl Dialog for Titles {
    fn title(&self) -> SharedString {
        "Repeat on every page".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Rows at the top", [0]),
            Row::new("Columns at the left", [1]),
        ]
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[0, 1]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let titles = PrintTitles {
            rows: lines(&text(controls, 0, cx), Axis::Rows)?,
            cols: lines(&text(controls, 1, cx), Axis::Cols)?,
        };
        let set = view.book.set_print_titles(view.sheet, titles);
        set.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

struct MarginFields;

impl Dialog for MarginFields {
    fn title(&self) -> SharedString {
        "Margins in centimeters".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Left and right", [0, 1]),
            Row::new("Top and bottom", [2, 3]),
            Row::new("Header and footer", [4, 5]),
            Row::new("Center across the page", [6]),
            Row::new("Center down the page", [7]),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let mut v = [0.0; 6];
        for (i, v) in v.iter_mut().enumerate() {
            let typed = text(controls, i, cx);
            let number = typed.trim().trim_end_matches("cm").trim().replace(',', ".");
            let cm: Option<f64> = number.parse().ok();
            let inches = cm.map(|cm| cm / 2.54);
            *v = inches
                .filter(|v| (0.0..=MAX_MARGIN).contains(v))
                .ok_or_else(|| format!("\"{typed}\" is no margin. Write a number like 1.8"))?;
        }
        let (across, down) = (checked(controls, 6), checked(controls, 7));
        let margins = Margins {
            left: v[0],
            right: v[1],
            top: v[2],
            bottom: v[3],
            header: v[4],
            footer: v[5],
        };
        let sheet = view.sheet;
        let set = view.book.set_page_setup(sheet, "Margins", |p| {
            // A number that only went through the box stays exact.
            let same = |a: f64, b: f64| (a - b).abs() < 0.002;
            let kept = inches(&p.margins)
                .iter()
                .zip(inches(&margins))
                .all(|(a, b)| same(*a, b));
            if !kept {
                p.margins = margins;
            }
            (p.center_x, p.center_y) = (across, down);
        });
        set.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

/// The fields for headers and footers: three for each, those of all pages
/// first, then of the first page and of even ones.
struct Headers;

const FIRST: usize = 18;
const EVEN: usize = 19;
/// What can be put into a header: its name in the box, and Excel's code.
const FIELDS: [(&str, &str); 7] = [
    ("[Page]", "&P"),
    ("[Pages]", "&N"),
    ("[Date]", "&D"),
    ("[Time]", "&T"),
    ("[File]", "&F"),
    ("[Path]", "&Z"),
    ("[Sheet]", "&A"),
];

/// Codes as names in brackets, `&P` as `[Page]`. Other codes, of fonts and
/// the like, stay as they are, and so nothing is lost.
pub(crate) fn readable(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some((name, c)) = FIELDS.iter().find(|(_, c)| rest.starts_with(c)) {
            out.push_str(name);
            rest = &rest[c.len()..];
        } else if rest.starts_with("&G") {
            out.push_str("[Picture]");
            rest = &rest[2..];
        } else {
            // The sign and what it is for, so that `&&P` stays `&&P`.
            let end = rest.char_indices().nth(2).map_or(rest.len(), |c| c.0);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn coded(text: &str) -> String {
    let mut out = text.to_owned();
    for (name, code) in FIELDS.iter().chain(&[("[Picture]", "&G")]) {
        out = out.replace(name, code);
    }
    // An "&" that begins no code stands for itself.
    let mut fixed = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(c) = chars.next() {
        fixed.push(c);
        if c == '&' {
            match chars.peek() {
                Some(n) if n.is_ascii_alphanumeric() || matches!(n, '&' | '"' | '+' | '-') => {
                    fixed.extend(chars.next());
                }
                _ => fixed.push('&'),
            }
        }
    }
    fixed
}

impl Headers {
    fn read(controls: &[Control], cx: &gpui::App) -> HeaderFooter {
        let set = |from: usize| {
            let part = |i: usize| coded(&text(controls, from + i, cx));
            HeaderTexts {
                header: join(&[part(0), part(1), part(2)]),
                footer: join(&[part(3), part(4), part(5)]),
            }
        };
        HeaderFooter {
            odd: set(0),
            first: checked(controls, FIRST).then(|| set(6)),
            even: checked(controls, EVEN).then(|| set(12)),
            ..HeaderFooter::default()
        }
    }
}

impl Dialog for Headers {
    fn title(&self) -> SharedString {
        "Header and footer: left, center, right".into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let pair = |name: &str, from: usize| {
            [("header", from), ("footer", from + 3)].map(|(end, from)| {
                let label = match name {
                    "" => format!("{}{}", end[..1].to_uppercase(), &end[1..]),
                    name => format!("{name}, {end}"),
                };
                Row::new(label, [from, from + 1, from + 2])
            })
        };
        let mut rows: Vec<Row> = pair("", 0).into();
        rows.push(Row::new("Another one on the first page", [FIRST]));
        if checked(controls, FIRST) {
            rows.extend(pair("First page", 6));
        }
        rows.push(Row::new("Another one on even pages", [EVEN]));
        if checked(controls, EVEN) {
            rows.extend(pair("Even pages", 12));
        }
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let names = ["Page", "Pages", "Date", "Time", "File", "Folder", "Sheet"];
        names.into_iter().zip(0..).collect()
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let Some((name, _)) = FIELDS.get(which) else {
            return false;
        };
        // Without a box chosen, into the middle of the header.
        let here = view.paper.field.unwrap_or(1);
        if let Some(Control::Text(f)) = controls.get(here) {
            f.update(cx, |f, cx| {
                let text = format!("{}{name}", f.text());
                f.set_text(&text, cx);
                f.move_to_end(cx);
            });
            view.focus_next = Some(f.focus_handle(cx));
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let new = Headers::read(controls, cx);
        let sets = [Some(&new.odd), new.first.as_ref(), new.even.as_ref()];
        if sets.into_iter().flatten().any(|t| !t.fits()) {
            return Err("A header or footer takes 255 letters. Make it shorter".into());
        }
        let set = view
            .book
            .set_page_setup(view.sheet, "Header and footer", |p| {
                let old = std::mem::take(&mut p.header);
                p.header = HeaderFooter {
                    odd: new.odd,
                    first: new.first,
                    even: new.even,
                    ..old
                };
            });
        set.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_names_in_the_boxes() {
        for (code, shown) in [
            ("Page &P of &N", "Page [Page] of [Pages]"),
            ("&\"Arial,Bold\"&14&A", "&\"Arial,Bold\"&14[Sheet]"),
            ("A && B &G", "A && B [Picture]"),
            ("&&P", "&&P"),
            ("&K04-024नेपाल &Z&F", "&K04-024नेपाल [Path][File]"),
        ] {
            assert_eq!(readable(code), shown);
            assert_eq!(coded(shown), code);
        }
        // A plain "&" is meant as one.
        assert_eq!(coded("A & B&"), "A && B&&");
    }

    #[test]
    fn titles_are_read_in_every_way() {
        assert_eq!(lines("1:2", Axis::Rows), Ok(Some((0, 1))));
        assert_eq!(lines("$3", Axis::Rows), Ok(Some((2, 2))));
        assert_eq!(lines("B2:C4", Axis::Rows), Ok(Some((1, 3))));
        assert_eq!(lines("B2:C4", Axis::Cols), Ok(Some((1, 2))));
        assert_eq!(lines("c:A", Axis::Cols), Ok(Some((0, 2))));
        assert_eq!(lines(" ", Axis::Cols), Ok(None));
        for wrong in ["A:B", "0", "1:", "99999999999"] {
            assert!(lines(wrong, Axis::Rows).is_err(), "{wrong}");
        }
        assert!(lines("ZZZZZZZZZZZ", Axis::Cols).is_err());
    }
}
