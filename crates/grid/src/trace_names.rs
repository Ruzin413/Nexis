//! The rest of the Formulas tab around the cells: formulas shown in place of
//! results, names in formulas and from labels, totals other than the sum,
//! and calculating by hand.

use ed_formula::CellAddr;
use ed_model::sheet::{CellRef, CellValue, name_problem};
use gpui::{Context, SharedString, Window, actions};

use crate::book::Book;
use crate::charts::sheet_area;
use crate::edit::LineEdit;
use crate::form::{Control, Dialog, Row, checked};
use crate::nav::Rect;
use crate::view::{Editing, Mode, SheetView, Target, short_message};

actions!(
    sheet_formulas,
    [
        InsertFunction,
        ShowFormulas,
        ToPrecedents,
        ToDependents,
        RemoveArrows,
        NamesFromSelection,
        CalculateNow,
        CalculateSheet,
        CalculateAll,
        RefreshPivot,
        RefreshPivots,
        GroupCells,
        UngroupCells,
        FlashFill,
        FormatCells,
        AsGeneral,
        AsNumber,
        AsTime,
        AsDate,
        AsMoney,
        AsPercent,
        AsScientific
    ]
);

pub(crate) fn bind_keys(cx: &mut gpui::App, context: &str) {
    use gpui::KeyBinding as Key;
    let on = Some(context);
    cx.bind_keys([
        Key::new("shift-f3", InsertFunction, on),
        Key::new("ctrl-`", ShowFormulas, on),
        Key::new("ctrl-[", ToPrecedents, on),
        Key::new("ctrl-]", ToDependents, on),
        Key::new("ctrl-shift-f3", NamesFromSelection, on),
        Key::new("f9", CalculateNow, on),
        Key::new("shift-f9", CalculateSheet, on),
        Key::new("ctrl-alt-f9", CalculateAll, on),
        Key::new("alt-f5", RefreshPivot, on),
        Key::new("ctrl-alt-f5", RefreshPivots, on),
        Key::new("alt-shift-right", GroupCells, on),
        Key::new("alt-shift-left", UngroupCells, on),
        Key::new("ctrl-e", FlashFill, on),
        Key::new("ctrl-1", FormatCells, on),
        Key::new("ctrl-~", AsGeneral, on),
        Key::new("ctrl-shift-`", AsGeneral, on),
        Key::new("ctrl-!", AsNumber, on),
        Key::new("ctrl-shift-1", AsNumber, on),
        Key::new("ctrl-@", AsTime, on),
        Key::new("ctrl-shift-2", AsTime, on),
        Key::new("ctrl-#", AsDate, on),
        Key::new("ctrl-shift-3", AsDate, on),
        Key::new("ctrl-%", AsPercent, on),
        Key::new("ctrl-shift-5", AsPercent, on),
        Key::new("ctrl-^", AsScientific, on),
        Key::new("ctrl-shift-6", AsScientific, on),
        Key::new("ctrl-$", AsMoney, on),
        Key::new("ctrl-shift-4", AsMoney, on),
    ]);
}

/// What calculating by hand left for later.
#[derive(Default)]
pub(crate) struct Stale {
    pub cells: Vec<CellAddr>,
    pub all: bool,
}

/// What the Formulas tab shows of the sheet.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FormulaState {
    pub shows_formulas: bool,
    pub arrows: bool,
    pub watches: bool,
    pub by_hand: bool,
    /// Something changed since the last calculation by hand.
    pub stale: bool,
    /// The names that a formula on this sheet can use.
    pub names: Vec<String>,
}

/// Where the labels are that become names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Labels {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
}

/// A name made from a label: what a name cannot have becomes an underscore.
fn name_from(label: &str) -> Option<String> {
    let taken = |c: char| c.is_whitespace() || c.is_ascii_punctuation() && !"_.\\?".contains(c);
    let mut name: String = label
        .trim()
        .chars()
        .map(|c| if taken(c) { '_' } else { c })
        .collect();
    if name.is_empty() {
        return None;
    }
    if name_problem(&name).is_some() {
        name.insert(0, '_');
    }
    name_problem(&name).is_none().then_some(name)
}

impl Book {
    /// The formula of a cell with `=`, while the sheet shows formulas.
    pub(crate) fn formula_shown(&self, sheet: usize, at: CellRef) -> Option<String> {
        let s = self.sheet(sheet).filter(|s| s.screen.formulas)?;
        let formula = s.cells.get(&at)?.formula.as_ref()?;
        Some(format!("={formula}"))
    }

    /// Which edges of a range look like labels for the rest.
    pub fn labels_guess(&self, sheet: usize, r: Rect) -> Labels {
        // Texts and gaps, but no other kind of value.
        let labels = |cells: &mut dyn Iterator<Item = CellRef>| {
            let mut any = false;
            for at in cells {
                match *self.value_at(sheet, at) {
                    CellValue::Text(_) => any = true,
                    CellValue::Empty => {}
                    _ => return false,
                }
            }
            any
        };
        // The first cells tell enough. The corner may belong to either edge,
        // so it counts only where it is all there is.
        const FIRST: u32 = 1000;
        let right = r.right.min(r.left + FIRST);
        let bottom = r.bottom.min(r.top + FIRST);
        let (cols, rows) = (r.cols() > 1, r.rows() > 1);
        let mut above = (r.left + u32::from(cols)..=right).map(|col| CellRef { row: r.top, col });
        let mut beside = (r.top + u32::from(rows)..=bottom).map(|row| CellRef { row, col: r.left });
        Labels {
            top: rows && labels(&mut above),
            left: cols && labels(&mut beside),
            ..Labels::default()
        }
    }

    /// Names the rows and columns of a range after their labels. Returns how
    /// many names there are, those that were there and changed included.
    pub fn names_from_labels(
        &mut self,
        sheet: usize,
        r: Rect,
        labels: Labels,
    ) -> Result<usize, String> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(0);
        };
        let Labels {
            top,
            left,
            bottom,
            right,
        } = labels;
        let edges = [(top, bottom, r.rows()), (left, right, r.cols())];
        if edges.iter().any(|e| u32::from(e.0) + u32::from(e.1) >= e.2) {
            return Err("Select the labels together with the cells they name".into());
        }
        let inner = Rect {
            top: r.top + u32::from(top),
            left: r.left + u32::from(left),
            bottom: r.bottom - u32::from(bottom),
            right: r.right - u32::from(right),
        };
        // Numbers name nothing, as in Excel.
        let label = |row, col| match &*self.value_at(sheet, CellRef { row, col }) {
            CellValue::Text(t) => name_from(t),
            _ => None,
        };
        let mut found: Vec<(String, Rect)> = Vec::new();
        if top && left {
            found.extend(label(r.top, r.left).map(|name| (name, inner)));
        }
        for (on, row) in [(top, r.top), (bottom, r.bottom)] {
            let cols = (inner.left..=inner.right).filter(|_| on);
            found.extend(cols.filter_map(|col| {
                let cells = Rect {
                    left: col,
                    right: col,
                    ..inner
                };
                Some((label(row, col)?, cells))
            }));
        }
        for (on, col) in [(left, r.left), (right, r.right)] {
            let last = inner.bottom.min(self.extent(sheet).0);
            let rows = (inner.top..=last).filter(|_| on);
            found.extend(rows.filter_map(|row| {
                let cells = Rect {
                    top: row,
                    bottom: row,
                    ..inner
                };
                Some((label(row, col)?, cells))
            }));
        }
        if found.is_empty() {
            return Err("There are no labels at these edges".into());
        }
        let mut list = self.names().to_vec();
        let mut places: std::collections::HashMap<String, usize> = list
            .iter()
            .enumerate()
            .filter(|(_, n)| n.sheet.is_none())
            .map(|(i, n)| (n.name.to_lowercase(), i))
            .collect();
        let count = found.len();
        for (name, cells) in found {
            let formula = sheet_area(&s.name, cells);
            let new = list.len();
            let i = *places.entry(name.to_lowercase()).or_insert(new);
            match list.get_mut(i) {
                Some(n) => n.formula = formula,
                None => list.push(ed_model::sheet::DefinedName {
                    name,
                    sheet: None,
                    formula,
                    hidden: false,
                }),
            }
        }
        self.set_names("Names from labels", list)
            .map_err(|e| short_message(&e))?;
        Ok(count)
    }

    pub fn calculates_by_hand(&self) -> bool {
        self.workbook().manual_calc
    }

    /// Whether something waits for [`Book::calculate`].
    pub fn is_stale(&self) -> bool {
        self.stale.all || !self.stale.cells.is_empty()
    }
}

struct FromLabels {
    cells: Rect,
}

impl Dialog for FromLabels {
    fn title(&self) -> SharedString {
        format!("Names for {}, from the labels in the", self.cells.name()).into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let names = ["Top row", "Left column", "Bottom row", "Right column"];
        let rows = names.into_iter().enumerate();
        rows.map(|(i, name)| Row::new(name, [i])).collect()
    }

    fn confirm(&self) -> &'static str {
        "Create"
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let [top, left, bottom, right] = std::array::from_fn(|i| checked(controls, i));
        let labels = Labels {
            top,
            left,
            bottom,
            right,
        };
        if labels == Labels::default() {
            return Err("Tick where the labels are".into());
        }
        view.book
            .names_from_labels(view.sheet, self.cells, labels)?;
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    pub fn formula_state(&self) -> FormulaState {
        let seen = |n: &&ed_model::sheet::DefinedName| {
            crate::name_box::shows(n) && n.sheet.is_none_or(|s| s == self.sheet)
        };
        let names = self.book.names().iter().filter(seen);
        FormulaState {
            shows_formulas: self.formulas_show(),
            arrows: self.has_arrows(),
            watches: self.shows_watches(),
            by_hand: self.book.calculates_by_hand(),
            stale: self.book.is_stale(),
            names: names.take(200).map(|n| n.name.clone()).collect(),
        }
    }

    pub(crate) fn formulas_show(&self) -> bool {
        let sheet = self.book.sheet(self.sheet);
        sheet.is_some_and(|s| s.screen.formulas)
    }

    pub fn toggle_formulas(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            self.change_screen("Show formulas", |s| s.formulas = !s.formulas, cx);
            self.scroll_to(self.sel.active);
        }
    }

    /// Puts text into the formula being typed, or begins one with it.
    pub fn insert_in_formula(&mut self, text: &str, cx: &mut Context<Self>) {
        match &mut self.edit {
            Some(e) if matches!(e.target, Target::Cell(_)) => {
                if e.line.text.is_empty() {
                    e.line.insert("=");
                }
                e.line.insert(text);
                e.point = None;
            }
            _ => {
                if !self.finish_edit(cx) {
                    return;
                }
                self.start_edit(Mode::Enter, Some(&format!("={text}")), false);
            }
        }
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    /// Like AutoSum, with another function, such as `AVERAGE`.
    pub fn auto_total(&mut self, function: &str, cx: &mut Context<Self>) {
        if !self.is_single() || !self.finish_edit(cx) {
            if !self.is_single() {
                self.message =
                    Some("Select the one cell that is to show the result, then try again".into());
                self.done(cx);
            }
            return;
        }
        crate::trace_functions::used_function(function);
        let sum = self.book.autosum_formula(self.sheet, self.sel.active);
        let text = sum.replacen("SUM", function, 1);
        let mut line = LineEdit::new(text.clone());
        if let (Some(open), Some(close)) = (text.find('('), text.rfind(')')) {
            line.sel = open + 1..close;
        }
        self.edit = Some(Editing {
            target: Target::Cell(self.sel.active),
            line,
            mode: Mode::Enter,
            in_bar: false,
            point: None,
        });
        self.done(cx);
    }

    /// Asks for a name for the selected cells.
    pub fn define_name(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            self.open_name(cx);
        }
    }

    /// Asks where the labels are, with a good guess ticked.
    pub fn open_names_from_labels(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let r = self.rect();
        if r.is_cell() {
            self.message = Some("Select the labels together with the cells they name".into());
            return self.done(cx);
        }
        let guess = self.book.labels_guess(self.sheet, r);
        let on = [guess.top, guess.left, guess.bottom, guess.right];
        let controls = on.into_iter().map(Control::Check).collect();
        self.open_form(FromLabels { cells: r }, controls, cx);
    }

    /// Whether formulas wait for F9.
    pub fn calculate_by_hand(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            self.book.set_by_hand(by_hand);
            self.after_book_change(cx);
            self.done(cx);
        }
    }

    pub fn calculate(&mut self, everything: bool, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            match everything {
                true => self.book.calculate_all(),
                false => self.book.calculate(),
            }
            self.after_book_change(cx);
            self.done(cx);
        }
    }

    pub fn calculate_sheet(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            self.book.calculate_sheet(self.sheet);
            self.after_book_change(cx);
            self.done(cx);
        }
    }

    /// The keys of the Formulas tab.
    pub(crate) fn formula_keys<E: gpui::InteractiveElement>(
        &self,
        e: E,
        cx: &mut Context<Self>,
    ) -> E {
        type Do = fn(&mut SheetView, &mut Context<SheetView>);
        fn on<A: gpui::Action, E: gpui::InteractiveElement>(
            e: E,
            f: Do,
            cx: &mut Context<SheetView>,
        ) -> E {
            e.on_action(cx.listener(move |v, _: &A, _: &mut Window, cx| f(v, cx)))
        }
        // While something is looked for, the key goes back, as before.
        let insert: Do = |v, cx| match v.find.is_some() {
            true => v.find_next(true, cx),
            false => v.insert_function(None, cx),
        };
        let e = on::<InsertFunction, _>(e, insert, cx);
        let e = on::<ShowFormulas, _>(e, |v, cx| v.toggle_formulas(cx), cx);
        let e = on::<ToPrecedents, _>(e, |v, cx| v.go_along(true, cx), cx);
        let e = on::<ToDependents, _>(e, |v, cx| v.go_along(false, cx), cx);
        let e = on::<RemoveArrows, _>(e, |v, cx| v.remove_arrows(cx), cx);
        let e = on::<NamesFromSelection, _>(e, |v, cx| v.open_names_from_labels(cx), cx);
        let e = on::<CalculateNow, _>(e, |v, cx| v.calculate(false, cx), cx);
        let e = on::<CalculateSheet, _>(e, |v, cx| v.calculate_sheet(cx), cx);
        let e = on::<CalculateAll, _>(e, |v, cx| v.calculate(true, cx), cx);
        let e = on::<RefreshPivot, _>(e, |v, cx| v.refresh_pivot(cx), cx);
        let e = on::<RefreshPivots, _>(e, |v, cx| v.refresh_all_pivots(cx), cx);
        let e = on::<GroupCells, _>(e, |v, cx| v.group_lines(true, cx), cx);
        let e = on::<UngroupCells, _>(e, |v, cx| v.group_lines(false, cx), cx);
        let e = on::<FlashFill, _>(e, |v, cx| v.flash_fill(cx), cx);
        let e = on::<FormatCells, _>(e, |v, cx| v.open_format_cells(0, cx), cx);
        let e = on::<AsGeneral, _>(e, |v, cx| v.set_number_format("General", cx), cx);
        let e = on::<AsNumber, _>(e, |v, cx| v.set_number_format("#,##0.00", cx), cx);
        let e = on::<AsTime, _>(e, |v, cx| v.set_number_format("h:mm AM/PM", cx), cx);
        let e = on::<AsDate, _>(e, |v, cx| v.set_number_format("d\\-mmm\\-yy", cx), cx);
        let e = on::<AsPercent, _>(e, |v, cx| v.set_number_format("0%", cx), cx);
        let e = on::<AsScientific, _>(e, |v, cx| v.set_number_format("0.00E+00", cx), cx);
        on::<AsMoney, _>(e, |v, cx| v.accounting("Rs.", true, cx), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_become_names() {
        let name = |s: &str| name_from(s).unwrap();
        assert_eq!(name(" Net sales "), "Net_sales");
        assert_eq!(name("Q1"), "_Q1");
        assert_eq!(name("2024"), "_2024");
        assert_eq!(name("Tax (%)"), "Tax____");
        assert_eq!(name("बिक्री मूल्य"), "बिक्री_मूल्य");
        assert_eq!(name_from("  "), None);
    }

    /// What Excel made of the same cells.
    #[test]
    fn numbers_are_no_labels_and_the_corner_names_all() {
        let mut b = Book::new();
        let rows = [
            ["Loan", "84973.5", "2024"],
            ["Rate", "1", "3"],
            ["Rate x", "5", "5"],
        ];
        for (row, texts) in (0..).zip(rows) {
            for (col, t) in (0..).zip(texts) {
                b.enter(0, CellRef { row, col }, t).unwrap();
            }
        }
        let r = Rect {
            top: 0,
            left: 0,
            bottom: 2,
            right: 2,
        };
        let guess = b.labels_guess(0, r);
        assert!(guess.left && !guess.top, "{guess:?}");
        let both = Labels {
            top: true,
            left: true,
            ..Labels::default()
        };
        assert_eq!(b.names_from_labels(0, r, both), Ok(3));
        let names = b.names().iter().map(|n| (&*n.name, &*n.formula));
        assert_eq!(
            names.collect::<Vec<_>>(),
            [
                ("Loan", "Sheet1!$B$2:$C$3"),
                ("Rate", "Sheet1!$B$2:$C$2"),
                ("Rate_x", "Sheet1!$B$3:$C$3")
            ]
        );
    }
}
