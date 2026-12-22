//! Dialogs about the protection of the sheet and the workbook.

use ed_model::sheet::{EditRange, Password, Permission, SheetProtection};
use gpui::{AppContext, Context, SharedString};

use crate::field::Field;
use crate::form::{Control, Dialog, Row, checked, text};
use crate::protect::Locked;
use crate::rule_form::{read_ranges, show_ranges};
use crate::view::{SheetView, short_message};

/// What each permission is called; the last ones are kept for real Excel.
fn name(what: Permission) -> &'static str {
    match what {
        Permission::SelectLocked => "Select locked cells",
        Permission::SelectUnlocked => "Select unlocked cells",
        Permission::FormatCells => "Format cells",
        Permission::FormatColumns => "Format columns",
        Permission::FormatRows => "Format rows",
        Permission::InsertColumns => "Insert columns",
        Permission::InsertRows => "Insert rows",
        Permission::InsertLinks => "Insert links",
        Permission::DeleteColumns => "Delete columns",
        Permission::DeleteRows => "Delete rows",
        Permission::Sort => "Sort",
        Permission::Filter => "Use the filter",
        Permission::Pivots => "Use pivot tables",
        Permission::Objects => "Change objects and notes",
        Permission::Scenarios => "Change scenarios",
    }
}

const WARNING: &str = "A forgotten password cannot be found again.";

fn both(controls: &[Control], cx: &gpui::App) -> Result<String, String> {
    let (one, two) = (text(controls, 0, cx), text(controls, 1, cx));
    match one == two {
        true => Ok(one),
        false => Err("The two passwords are not the same.".into()),
    }
}

struct ProtectSheet;

impl Dialog for ProtectSheet {
    fn title(&self) -> SharedString {
        "Protect sheet".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![
            Row::new("Password", [0]),
            Row::new("Again", [1]),
            Row::new(WARNING, []),
            Row::new("Everybody may still:", []),
        ];
        let all = Permission::ALL.into_iter().enumerate();
        rows.extend(all.map(|(i, what)| Row::new(name(what), [i + 2])));
        rows
    }

    fn confirm(&self) -> &'static str {
        "Protect"
    }

    /// Who selects locked cells also selects the others, as in Excel.
    fn changed(&mut self, _: &SheetView, controls: &mut Vec<Control>, which: usize) {
        let on = checked(controls, which);
        match which {
            2 if on => controls[3] = Control::Check(true),
            3 if !on => controls[2] = Control::Check(false),
            _ => {}
        }
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let password = both(controls, cx)?;
        let sheet = view.sheet_index();
        let old = view.book().sheet(sheet).map(|s| s.protection.clone());
        let mut new = SheetProtection {
            on: true,
            password: Password::new(&password),
            ..old.unwrap_or_default()
        };
        for (i, what) in Permission::ALL.into_iter().enumerate() {
            new.permit(what, checked(controls, i + 2));
        }
        let done = view.update_book(cx, |book| book.protect_sheet(sheet, new));
        done.map_err(|e| short_message(&e))
    }
}

struct ProtectBook;

impl Dialog for ProtectBook {
    fn title(&self) -> SharedString {
        "Protect workbook".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new(
                "No sheet can then be added, deleted, renamed, moved, hidden or shown.",
                [],
            ),
            Row::new("Password", [0]),
            Row::new("Again", [1]),
            Row::new(WARNING, []),
        ]
    }

    fn confirm(&self) -> &'static str {
        "Protect"
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let password = both(controls, cx)?;
        let done = view.update_book(cx, |book| book.protect_book(&password));
        done.map_err(|e| short_message(&e))
    }
}

/// What a password is asked for.
#[derive(Clone, Copy)]
enum Opens {
    Sheet,
    Book,
    /// The ranges for editing around the active cell.
    Ranges,
}

struct AskPassword(Opens);

impl Dialog for AskPassword {
    fn title(&self) -> SharedString {
        match self.0 {
            Opens::Sheet => "Unprotect sheet",
            Opens::Book => "Unprotect workbook",
            Opens::Ranges => "Password for these cells",
        }
        .into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("Password", [0])]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let password = text(controls, 0, cx);
        let (sheet, at) = (view.sheet_index(), view.selection().active);
        let what = self.0;
        let done = view.update_book(cx, |book| match what {
            Opens::Sheet => book.unprotect_sheet(sheet, &password),
            Opens::Book => book.unprotect_book(&password),
            Opens::Ranges => Ok(book.open_ranges(sheet, at, &password)),
        });
        match done {
            Ok(true) => Ok(()),
            Ok(false) => Err("This is not the password. Look at Caps Lock and try again.".into()),
            Err(e) => Err(short_message(&e)),
        }
    }
}

/// The list of ranges, and the boxes for one more: name, cells, password.
struct EditRanges {
    list: Vec<EditRange>,
}

impl EditRanges {
    fn add(&mut self, controls: &[Control], cx: &gpui::App) -> Result<(), String> {
        let (name, cells) = (text(controls, 0, cx), text(controls, 1, cx));
        let name = name.trim();
        if name.is_empty() {
            return Err("The range needs a name.".into());
        }
        if self
            .list
            .iter()
            .any(|r| r.name.to_lowercase() == name.to_lowercase())
        {
            return Err(format!("There is a range named {name} already."));
        }
        let ranges = read_ranges(&cells).filter(|r| !r.is_empty());
        let ranges = ranges.ok_or("Type the cells, such as A1:B9.")?;
        self.list.push(EditRange {
            name: name.to_owned(),
            ranges,
            password: Password::new(&text(controls, 2, cx)),
        });
        Ok(())
    }
}

const ADD: usize = usize::MAX;

impl Dialog for EditRanges {
    fn title(&self) -> SharedString {
        "Allow edit ranges".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new(
            "Cells that can be changed while the sheet is protected:",
            [],
        )];
        rows.extend(self.list.iter().enumerate().map(|(i, r)| {
            let how = match r.password {
                Some(_) => "with a password",
                None => "by everybody",
            };
            let label = format!("{}: {}, {how}", r.name, show_ranges(&r.ranges));
            Row {
                remove: Some(i),
                ..Row::new(label, [])
            }
        }));
        rows.extend([
            Row::new("Name", [0]),
            Row::new("Cells", [1]),
            Row {
                buttons: vec![("Add", ADD)],
                ..Row::new("Password", [2])
            },
        ]);
        rows
    }

    fn ranges(&self) -> &'static [usize] {
        &[1]
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        if which != ADD {
            if which < self.list.len() {
                self.list.remove(which);
            }
            return false;
        }
        match self.add(controls, cx) {
            Ok(()) => {
                for i in [0, 1, 2] {
                    if let Some(Control::Text(f)) = controls.get(i) {
                        f.update(cx, |f, cx| f.set_text("", cx));
                    }
                }
            }
            Err(e) => view.tell(e, cx),
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let mut all = EditRanges {
            list: self.list.clone(),
        };
        // What was typed and not added yet belongs to it too.
        if !text(controls, 0, cx).trim().is_empty() {
            all.add(controls, cx)?;
        }
        let sheet = view.sheet_index();
        let Some(old) = view.book().sheet(sheet).map(|s| s.protection.clone()) else {
            return Ok(());
        };
        if old.edit_ranges == all.list {
            return Ok(());
        }
        let new = SheetProtection {
            edit_ranges: all.list,
            ..old
        };
        let done = view.update_book(cx, |book| book.protect_sheet(sheet, new));
        done.map_err(|e| short_message(&e))
    }
}

impl SheetView {
    fn new_secret(&self, hint: &'static str, cx: &mut Context<Self>) -> Control {
        Control::Text(cx.new(|cx| Field::secret(hint, cx)))
    }

    /// Shows a line under the formula bar.
    pub(crate) fn tell(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.message = Some(message.into());
        cx.notify();
    }

    /// Asks how to protect the sheet, or ends its protection.
    pub fn toggle_sheet_protection(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let sheet = self.sheet_index();
        let Some(p) = self.book().sheet(sheet).map(|s| s.protection.clone()) else {
            return;
        };
        if p.on {
            if p.password.is_some() {
                let field = self.new_secret("", cx);
                return self.open_form(AskPassword(Opens::Sheet), vec![field], cx);
            }
            return self.formatting(cx, |book, sheet, _| {
                book.unprotect_sheet(sheet, "").map(|_| ())
            });
        }
        let mut controls = vec![self.new_secret("Not needed", cx), self.new_secret("", cx)];
        controls.extend(Permission::ALL.map(|what| Control::Check(p.permits(what))));
        self.open_form(ProtectSheet, controls, cx);
    }

    /// Asks how to protect the order of the sheets, or ends it.
    pub fn toggle_book_protection(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let p = &self.book().workbook().protection;
        let (on, secret) = (p.structure, p.password.is_some());
        match (on, secret) {
            (true, true) => {
                let field = self.new_secret("", cx);
                self.open_form(AskPassword(Opens::Book), vec![field], cx);
            }
            (true, false) => {
                self.formatting(cx, |book, _, _| book.unprotect_book("").map(|_| ()));
            }
            (false, _) => {
                let controls = vec![self.new_secret("Not needed", cx), self.new_secret("", cx)];
                self.open_form(ProtectBook, controls, cx);
            }
        }
    }

    /// Which cells stay open while the sheet is protected.
    pub fn ask_edit_ranges(&mut self, cx: &mut Context<Self>) {
        let sheet = self.sheet_index();
        let Some(s) = self.book().sheet(sheet) else {
            return;
        };
        if s.protection.on {
            return self.tell("Unprotect the sheet first to change these ranges.", cx);
        }
        let list = s.protection.edit_ranges.clone();
        let name = format!("Range{}", list.len() + 1);
        let here: Vec<_> = self.rects().into_iter().map(Into::into).collect();
        let controls = vec![
            self.new_field("", &name, cx),
            self.new_field(&show_ranges(&here), "A1:B9", cx),
            self.new_secret("Not needed", cx),
        ];
        self.open_form(EditRanges { list }, controls, cx);
    }

    /// Locks the selected cells or unlocks them, which counts once the sheet
    /// is protected.
    pub fn toggle_locked(&mut self, cx: &mut Context<Self>) {
        let ranges = self.rects();
        let sheet = self.sheet_index();
        let locked = !self
            .book()
            .cell_style(sheet, self.selection().active)
            .unlocked;
        self.formatting(cx, |book, sheet, _| {
            book.set_locked(sheet, &ranges, Some(!locked), None)
        });
    }

    /// Hides the formulas of the selected cells while the sheet is
    /// protected, or shows them again.
    pub fn toggle_formula_hidden(&mut self, cx: &mut Context<Self>) {
        let ranges = self.rects();
        let sheet = self.sheet_index();
        let style = self.book().cell_style(sheet, self.selection().active);
        let hidden = style.formula_hidden;
        self.formatting(cx, |book, sheet, _| {
            book.set_locked(sheet, &ranges, None, Some(!hidden))
        });
    }

    /// Before typing into the active cell: `true`, with word to the user, if
    /// it cannot be changed.
    pub(crate) fn stops_typing(&mut self, cx: &mut Context<Self>) -> bool {
        let at = self.selection().active;
        match self.book().locked(self.sheet_index(), at) {
            None => false,
            Some(Locked::Whole) => {
                self.tell(
                    "This cell is protected. To change it, choose Review > Unprotect Sheet first.",
                    cx,
                );
                true
            }
            Some(Locked::Range) => {
                let field = self.new_secret("", cx);
                self.open_form(AskPassword(Opens::Ranges), vec![field], cx);
                true
            }
        }
    }
}
