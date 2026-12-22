//! Names for cells: the box left of the formula bar that shows and takes
//! them, and the dialog that lists them.

use ed_formula::{Area, Expr, parse};
use ed_model::sheet::{DefinedName, name_problem};
use ed_model::sheet_ops::SheetOp;
use gpui::{
    Context, Entity, Focusable, IntoElement, MouseButton, SharedString, Subscription, div,
    prelude::*, px, rgb,
};

use crate::book::{Book, BookError};
use crate::charts::sheet_area;
use crate::field::{Field, FieldEvent};
use crate::form::{Control, Dialog, Row, text};
use crate::nav::Rect;
use crate::view::{Drag, SheetView, short_message, theme};

/// The name box while something is typed in it.
pub(crate) struct NameBox {
    field: Entity<Field>,
    _watch: Subscription,
}

/// Whether people get to see the name: not those files keep for themselves.
pub(crate) fn shows(n: &DefinedName) -> bool {
    !n.hidden && !n.name.starts_with("_xlnm.")
}

pub(crate) fn area_of(a: Area) -> (usize, Rect) {
    let r = Rect {
        top: a.first_row,
        left: a.first_col,
        bottom: a.last_row,
        right: a.last_col,
    };
    (a.sheet as usize, r)
}

impl Book {
    pub fn names(&self) -> &[DefinedName] {
        &self.workbook().names
    }

    fn named_area(&self, sheet: usize, n: &DefinedName) -> Option<(usize, Rect)> {
        let own = n.sheet.map(|s| s as u32);
        let Expr::Ref(r) = self.name(own, &n.name)? else {
            return None;
        };
        let sheet = n.sheet.unwrap_or(sheet) as u32;
        r.area(sheet, &|s| self.sheet_named(s)).map(area_of)
    }

    /// The name of exactly these cells, if they have one.
    pub fn name_of(&self, sheet: usize, r: Rect) -> Option<&str> {
        let seen = |n: &&DefinedName| shows(n) && n.sheet.is_none_or(|s| s == sheet);
        let mut names = self.names().iter().filter(seen);
        let found = names.find(|n| self.named_area(sheet, n) == Some((sheet, r)));
        found.map(|n| n.name.as_str())
    }

    /// The cells that a name, or a reference such as `B5` or `Sheet2!A1:C3`,
    /// stands for.
    pub fn cells_named(&self, sheet: usize, text: &str) -> Option<(usize, Rect)> {
        let text = text.trim();
        let named = |own: bool| {
            let mut names = self.names().iter();
            names.find(|n| {
                n.name.to_lowercase() == text.to_lowercase() && n.sheet == own.then_some(sheet)
            })
        };
        if let Some(n) = named(true).or_else(|| named(false)) {
            return self.named_area(sheet, n);
        }
        if let Some((sheet, t)) = self.workbook().table(text) {
            return Some((sheet, t.data().into()));
        }
        let Expr::Ref(r) = parse(text).ok()? else {
            return None;
        };
        r.area(sheet as u32, &|n| self.sheet_named(n)).map(area_of)
    }

    /// The same for several areas of one sheet, such as `A1:A9,C1:C9`. They
    /// come without cells in common.
    pub fn areas_named(&self, sheet: usize, text: &str) -> Option<(usize, Vec<Rect>)> {
        if let Some((sheet, r)) = self.cells_named(sheet, text) {
            return Some((sheet, vec![r]));
        }
        let mut areas = Vec::new();
        let mut on = None;
        for part in text.split(',') {
            let (at, r) = self.cells_named(on.unwrap_or(sheet), part)?;
            if on.is_some_and(|s| s != at) {
                return None;
            }
            on = Some(at);
            crate::ranges::cut(&mut areas, r);
            areas.push(r);
        }
        Some((on?, areas))
    }

    /// Gives cells a name for the whole workbook, or says why it cannot be.
    pub fn define_name(&mut self, name: &str, sheet: usize, r: Rect) -> Result<(), String> {
        let Some(s) = self.sheet(sheet) else {
            return Err("There is no such sheet".into());
        };
        let formula = sheet_area(&s.name, r);
        self.set_name(name, &formula)
    }

    /// Makes a name stand for a formula, given without `=`.
    pub fn set_name(&mut self, name: &str, formula: &str) -> Result<(), String> {
        if let Some(problem) = name_problem(name) {
            return Err(problem.into());
        }
        let mut list = self.names().to_vec();
        let same = |n: &&mut DefinedName| {
            n.sheet.is_none() && n.name.to_lowercase() == name.to_lowercase()
        };
        let label = match list.iter_mut().find(same) {
            Some(n) => {
                n.formula = formula.to_owned();
                "Change name"
            }
            None => {
                list.push(DefinedName {
                    name: name.to_owned(),
                    sheet: None,
                    formula: formula.to_owned(),
                    hidden: false,
                });
                "New name"
            }
        };
        self.set_names(label, list).map_err(|e| e.to_string())
    }

    pub fn set_names(&mut self, label: &str, list: Vec<DefinedName>) -> Result<(), BookError> {
        Ok(self.apply(label, &[SheetOp::SetNames(list)])?)
    }
}

/// Lists the names of the workbook.
struct Names {
    list: Vec<DefinedName>,
    /// The first one shown, of those that are not hidden.
    from: usize,
}

const EDIT: usize = 0;
const GO: usize = 1;
const REMOVE: usize = 2;
const ACTIONS: usize = 3;
const NEW: usize = usize::MAX;
const BACK: usize = usize::MAX - 1;
const ON: usize = usize::MAX - 2;
/// Most names the dialog shows at once.
const SHOWN: usize = 12;

impl Names {
    fn shown(&self) -> impl Iterator<Item = (usize, &DefinedName)> {
        self.list.iter().enumerate().filter(|(_, n)| shows(n))
    }
}

impl Dialog for Names {
    fn title(&self) -> SharedString {
        match self.shown().count() {
            0 => "This workbook has no names yet".into(),
            n if n > SHOWN => {
                let last = (self.from + SHOWN).min(n);
                format!("Names {} to {last} of {n}", self.from + 1).into()
            }
            _ => "Names in this workbook".into(),
        }
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let row = |(i, n): (usize, &DefinedName)| Row {
            buttons: vec![("Go to", i * ACTIONS + GO), ("Edit", i * ACTIONS + EDIT)],
            remove: Some(i * ACTIONS + REMOVE),
            ..Row::new(format!("{}  ·  ={}", n.name, n.formula), [])
        };
        self.shown().skip(self.from).take(SHOWN).map(row).collect()
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let mut out = vec![("New name…", NEW)];
        if self.from > 0 {
            out.push(("Previous", BACK));
        }
        if self.shown().count() > self.from + SHOWN {
            out.push(("Next", ON));
        }
        out
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        if which == NEW {
            view.keep_names(&self.list, cx);
            view.open_name(cx);
            return false;
        }
        if which == BACK || which == ON {
            self.from = match which {
                BACK => self.from.saturating_sub(SHOWN),
                _ => self.from + SHOWN,
            };
            return false;
        }
        let i = which / ACTIONS;
        match which % ACTIONS {
            REMOVE => {
                self.list.remove(i);
                if self.shown().count() <= self.from {
                    self.from = self.from.saturating_sub(SHOWN);
                }
                false
            }
            EDIT => {
                view.keep_names(&self.list, cx);
                if let Some(n) = self.list.get(i) {
                    view.edit_name(n.clone(), cx);
                }
                false
            }
            _ => {
                view.keep_names(&self.list, cx);
                let to = self.list.get(i);
                let to = to.and_then(|n| view.book.named_area(view.sheet, n));
                match to {
                    Some((sheet, r)) => view.go_to(sheet, r, cx),
                    None => view.message = Some("This name does not stand for cells".into()),
                }
                true
            }
        }
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        view.keep_names(&self.list, cx);
        Ok(())
    }
}

/// A new name, or what an old one stands for.
struct EditName {
    old: Option<DefinedName>,
}

impl Dialog for EditName {
    fn title(&self) -> SharedString {
        match &self.old {
            Some(n) => n.name.clone().into(),
            None => "New name".into(),
        }
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let refers = Row::new("Stands for", [1]);
        match self.old {
            Some(_) => vec![refers],
            None => vec![Row::new("Name", [0]), refers],
        }
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let formula = text(controls, 1, cx);
        let formula = formula.trim().trim_start_matches('=');
        if formula.is_empty() {
            return Err("Enter cells or a formula, such as =Sheet1!$A$1:$B$9".into());
        }
        let formula = match parse(formula) {
            Ok(e) => e.to_formula(),
            Err(e) => return Err(e.message.to_string()),
        };
        match &self.old {
            None => {
                let name = text(controls, 0, cx).trim().to_owned();
                if view.book.cells_named(view.sheet, &name).is_some() {
                    return Err(format!("{name} is taken"));
                }
                view.book.set_name(&name, &formula)?;
            }
            Some(old) => {
                let mut list = view.book.names().to_vec();
                let same = |n: &&mut DefinedName| n.name == old.name && n.sheet == old.sheet;
                if let Some(n) = list.iter_mut().find(same) {
                    n.formula = formula;
                }
                let done = view.book.set_names("Change name", list);
                done.map_err(|e| short_message(&e))?;
            }
        }
        view.after_book_change(cx);
        view.open_names(cx);
        Ok(())
    }
}

impl SheetView {
    /// Opens the list of names.
    pub fn open_names(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            let list = self.book.names().to_vec();
            self.open_form(Names { list, from: 0 }, Vec::new(), cx);
        }
    }

    fn keep_names(&mut self, list: &[DefinedName], cx: &mut Context<Self>) {
        if list != self.book.names() {
            let result = self.book.set_names("Change names", list.to_vec());
            self.message = result.err().map(|e| short_message(&e));
            self.after_book_change(cx);
        }
    }

    /// Opens the dialog for a new name of the selected cells.
    pub fn open_name(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.book.sheet(self.sheet) else {
            return;
        };
        let cells = format!("={}", sheet_area(&s.name, self.rect()));
        let controls = vec![
            self.new_field("", "Name", cx),
            self.new_field(&cells, "=Sheet1!$A$1:$B$9", cx),
        ];
        self.open_form(EditName { old: None }, controls, cx);
    }

    fn edit_name(&mut self, old: DefinedName, cx: &mut Context<Self>) {
        let formula = format!("={}", old.formula);
        let controls = vec![
            Control::Check(false),
            self.new_field(&formula, "=Sheet1!$A$1:$B$9", cx),
        ];
        self.open_form(EditName { old: Some(old) }, controls, cx);
    }

    /// Shows and selects cells, on another sheet too.
    pub fn go_to(&mut self, sheet: usize, r: Rect, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        if sheet != self.sheet {
            self.set_sheet(sheet, cx);
        }
        self.sel.select_rect(r);
        self.scroll_to(r.top_left());
        self.done(cx);
    }

    /// Lets the user type a cell or name into the name box.
    pub(crate) fn open_name_box(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        self.close_panels();
        let now = self.name_shown();
        let field = cx.new(|cx| Field::new(&now, "Cell or name", cx));
        field.update(cx, |f, cx| f.select_all(cx));
        self.focus_next = Some(field.focus_handle(cx));
        let watch = cx.subscribe(&field, |v, _, e, cx| match e {
            FieldEvent::Enter { .. } => v.enter_name_box(cx),
            FieldEvent::Escape | FieldEvent::Tab { .. } => v.close_name_box(cx),
            _ => {}
        });
        self.name_box = Some(NameBox {
            field,
            _watch: watch,
        });
        cx.notify();
    }

    fn close_name_box(&mut self, cx: &mut Context<Self>) {
        self.name_box = None;
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    /// Goes to the cells typed, or names the selected ones.
    fn enter_name_box(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &self.name_box else { return };
        let typed = b.field.read(cx).text().trim().to_owned();
        self.close_name_box(cx);
        self.message = None;
        if typed.is_empty() {
            return;
        }
        match self.book.areas_named(self.sheet, &typed) {
            Some((sheet, areas)) => {
                if sheet != self.sheet {
                    self.set_sheet(sheet, cx);
                }
                self.select_ranges(areas, cx);
            }
            None => {
                let r = self.rect();
                self.message = self.book.define_name(&typed, self.sheet, r).err();
                self.after_book_change(cx);
                self.done(cx);
            }
        }
    }

    /// What the name box says while nothing is typed in it.
    fn name_shown(&self) -> String {
        let active = self.sel.active;
        let r = match self.is_single() {
            true => Rect::cell(active),
            false => self.rect(),
        };
        if matches!(self.drag, Drag::Cells) && !self.is_single() {
            return format!("{}R x {}C", r.rows(), r.cols());
        }
        let named = self.book.name_of(self.sheet, r);
        named.map_or_else(|| crate::nav::cell_name(active), str::to_owned)
    }

    pub(crate) fn render_name_box(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = div()
            .id("name-box")
            .flex_none()
            .w(px(120.))
            .h_full()
            .flex()
            .items_center()
            .border_r_1()
            .border_color(rgb(theme::BORDER));
        match &self.name_box {
            Some(b) => shown.child(b.field.clone()),
            None => shown
                .px_2()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(self.name_shown()),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, _, _, cx| v.open_name_box(cx)),
                ),
        }
    }
}
