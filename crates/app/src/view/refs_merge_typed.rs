//! A list of people that is typed here. It is kept in an Excel file, which
//! Word and Excel read too.

use std::path::PathBuf;
use std::sync::Arc;

use ed_model::doc::Recipients;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, Entity, SharedString, Window};

use super::DocumentView;
use super::refs_merge::say;
use super::refs_merge_list::{COLUMNS, List, TYPED, written};
use crate::files::disk::{self, RealIo};

/// The boxes of a person. A list typed here has no more columns.
const BOXES: [&str; 30] = [
    "c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10", "c11", "c12", "c13", "c14",
    "c15", "c16", "c17", "c18", "c19", "c20", "c21", "c22", "c23", "c24", "c25", "c26", "c27",
    "c28", "c29",
];
/// Boxes on one page of the dialog.
const ON_A_PAGE: usize = 12;

type Rows = Vec<Vec<String>>;

fn rows_of(data: &Recipients) -> Rows {
    (0..data.len()).map(|r| data.row(r).to_vec()).collect()
}

fn typed(form: &Form, count: usize) -> Vec<String> {
    let one = |id: &&str| form.text(id).trim().replace(['\r', '\n'], " ");
    BOXES[..count].iter().map(one).collect()
}

impl DocumentView {
    /// Asks where the new list is to be kept, then for the first person.
    pub(super) fn type_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"));
        let folder = self.mail_folder().or(home).unwrap_or_default();
        let name = format!("{TYPED}.xlsx");
        let path = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let _ = this.update_in(cx, |v, window, cx| {
                let path = disk::with_ext(path, "xlsx");
                let columns = COLUMNS.map(String::from).to_vec();
                v.write_list(path, columns, Vec::new(), None, true, window, cx);
            });
        })
        .detach();
    }

    /// Writes the list, away from the window's thread, and uses it. `moved`
    /// is a person who was changed: the mark before the name stays as it
    /// was. `asks` goes on with the next person.
    #[allow(clippy::too_many_arguments)]
    fn write_list(
        &mut self,
        path: PathBuf,
        columns: Vec<String>,
        rows: Rows,
        moved: Option<(u64, usize)>,
        asks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = path.clone();
        let write = cx.background_executor().spawn(async move {
            let bytes = written(&columns, &rows)?;
            disk::replace_safely(&to, &bytes, &mut RealIo).map_err(|e| e.to_string())?;
            Ok::<_, String>(Recipients::new(columns, rows))
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = write.await;
            let _ = this.update_in(cx, |v, window, cx| {
                let data = match done {
                    Ok(data) => data,
                    Err(why) => {
                        let text =
                            format!("The list could not be saved in\n{}\n{why}", path.display());
                        return say("Recipients", text, window, cx);
                    }
                };
                let new_tag = moved.map(|(old, row)| (old, data.tag(row)));
                let list = List {
                    data,
                    table: TYPED.into(),
                    typed: true,
                };
                v.take_list(path, list, window, cx);
                let left = v.word().and_then(|e| e.mail_merge()).cloned();
                if let Some((old, new)) = new_tag
                    && old != new
                    && left.is_some_and(|m| m.left_out.contains(&old))
                {
                    v.set_mail("Choose recipients", window, cx, |m| {
                        m.left_out.remove(&old);
                        m.left_out.insert(new);
                    });
                }
                if asks {
                    v.ask_typed(None, window, cx);
                }
            });
        })
        .detach();
    }

    /// Asks for a person: a new one, or the one in this row of the list.
    pub(super) fn ask_typed(
        &mut self,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = self.people().cloned().filter(|_| self.people_typed()) else {
            return;
        };
        let count = data.columns().len().min(BOXES.len());
        let one = |i: usize| {
            let old = row.map_or("", |r| data.value(r, i));
            Row::new(data.columns()[i].clone(), Input::text(BOXES[i], old))
        };
        let view = cx.entity();
        let another = view.clone();
        let mut dialog = Dialog::new(match row {
            Some(_) => "Change Person",
            None => "Add Person",
        })
        .width(480.);
        for (n, from) in (0..count).step_by(ON_A_PAGE).enumerate() {
            let rows: Vec<Row> = (from..count.min(from + ON_A_PAGE)).map(one).collect();
            let name = if n == 0 { "Person" } else { "More" };
            dialog = dialog.page(if count > ON_A_PAGE { name } else { "" }, rows);
        }
        if row.is_none() {
            dialog = dialog.button("Add and Go On", move |form, window, cx| {
                let cells = typed(form, count);
                if cells.iter().all(String::is_empty) {
                    return form.set_error(Some("Write a name first.".into()), cx);
                }
                form.close(window, cx);
                let view = another.clone();
                window.defer(cx, move |window, cx| {
                    view.update(cx, |v, cx| v.keep_typed(None, cells, true, window, cx));
                });
            });
        }
        dialog
            .confirm(if row.is_some() { "Change" } else { "Add" })
            .on_ok(move |form, window, cx| {
                let cells = typed(form, count);
                if cells.iter().all(String::is_empty) {
                    return Err("Write a name first.".into());
                }
                view.update(cx, |v, cx| v.keep_typed(row, cells, false, window, cx));
                Ok(())
            })
            .open(window, cx);
    }

    fn keep_typed(
        &mut self,
        row: Option<usize>,
        cells: Vec<String>,
        asks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((path, data)) = self.typed_list() else {
            return;
        };
        let mut rows = rows_of(&data);
        let moved = row.map(|r| (data.tag(r), r));
        match row.and_then(|r| rows.get_mut(r)) {
            // Columns without a box stay as they are.
            Some(old) => old
                .splice(..cells.len().min(old.len()), cells)
                .for_each(drop),
            None => rows.push(cells),
        }
        let columns = data.columns().to_vec();
        self.write_list(path, columns, rows, moved, asks, window, cx);
    }

    pub(super) fn delete_typed(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, data)) = self.typed_list() else {
            return;
        };
        if row >= data.len() {
            return;
        }
        let name = super::refs_merge_pane::name_of(&data, row);
        let view = cx.entity();
        Dialog::new("Delete Person")
            .rows([Row::note(format!(
                "Take {name} off the list? The list has no Undo: to leave someone out of \
                 this letter only, take away the check mark instead."
            ))])
            .confirm("Delete")
            .on_ok(move |_, window, cx| {
                let mut rows = rows_of(&data);
                rows.remove(row);
                let path = path.clone();
                let columns = data.columns().to_vec();
                view.update(cx, |v, cx| {
                    v.write_list(path, columns, rows, None, false, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    fn typed_list(&self) -> Option<(PathBuf, Arc<Recipients>)> {
        let path = self.people_file().filter(|_| self.people_typed())?;
        Some((path.to_path_buf(), self.people()?.clone()))
    }

    /// Adds, renames and deletes what is asked about each person.
    pub(super) fn ask_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, data)) = self.typed_list() else {
            return;
        };
        let names = |d: &Recipients| -> Vec<SharedString> {
            d.columns().iter().map(|c| c.clone().into()).collect()
        };
        let chosen = |f: &Form| f.chosen("columns").is_some();
        let named = |f: &Form| !f.text("name").trim().is_empty();
        let view = cx.entity();
        let press = |what: Change| {
            let view = view.clone();
            move |form: &mut Form, window: &mut Window, cx: &mut Context<Form>| {
                change_columns(&view, form, what, window, cx);
            }
        };
        Dialog::new("Columns")
            .width(460.)
            .rows([
                Row::wide(Input::list("columns", names(&data), None, 230.)),
                Row::new(
                    "Name",
                    Input::text("name", "").hint("Such as Membership Number"),
                ),
                Row::wides([
                    Input::button("add", "Add", press(Change::Add)).enabled(named),
                    Input::button("rename", "Rename", press(Change::Rename))
                        .enabled(move |f| chosen(f) && named(f)),
                    Input::button("delete", "Delete", press(Change::Delete)).enabled(chosen),
                ]),
            ])
            .only_close()
            .open(window, cx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Add,
    Rename,
    Delete,
}

fn change_columns(
    view: &Entity<DocumentView>,
    form: &mut Form,
    what: Change,
    window: &mut Window,
    cx: &mut Context<Form>,
) {
    let Some((path, data)) = view.read(cx).typed_list() else {
        return;
    };
    let (mut columns, mut rows) = (data.columns().to_vec(), rows_of(&data));
    let name = form.text("name").trim().to_string();
    let at = form.chosen("columns").filter(|i| *i < columns.len());
    let there = data
        .column(&name)
        .filter(|c| what != Change::Rename || Some(*c) != at);
    let wrong = match (what, at) {
        (Change::Delete, Some(i)) => {
            let used = (0..data.len())
                .filter(|r| !data.value(*r, i).is_empty())
                .count();
            match (used, columns.len()) {
                (_, 1) => Some("A list needs a column.".to_string()),
                (0, _) => None,
                (n, _) => Some(format!(
                    "{n} of the people have something there. Empty it first."
                )),
            }
        }
        (Change::Add, _) if columns.len() >= BOXES.len() => Some(format!(
            "A list typed here has at most {} columns.",
            BOXES.len()
        )),
        (Change::Add | Change::Rename, _) if there.is_some() => {
            Some("There is a column with this name.".to_string())
        }
        (Change::Add, _) | (Change::Rename, Some(_)) => None,
        _ => return,
    };
    if let Some(wrong) = wrong {
        return form.set_error(Some(wrong.into()), cx);
    }
    match (what, at) {
        (Change::Add, _) => {
            columns.push(name);
            rows.iter_mut().for_each(|r| r.push(String::new()));
        }
        (Change::Rename, Some(i)) => columns[i] = name,
        (Change::Delete, Some(i)) => {
            columns.remove(i);
            for r in rows.iter_mut().filter(|r| i < r.len()) {
                r.remove(i);
            }
        }
        _ => return,
    }
    let shown: Vec<SharedString> = columns.iter().map(|c| c.clone().into()).collect();
    let new = (what == Change::Add).then(|| shown.len() - 1);
    form.set_options("columns", shown, new, cx);
    form.set_text("name", "", cx);
    form.set_error(None, cx);
    let view = view.clone();
    window.defer(cx, move |window, cx| {
        view.update(cx, |v, cx| {
            v.write_list(path, columns, rows, None, false, window, cx);
        });
    });
}
