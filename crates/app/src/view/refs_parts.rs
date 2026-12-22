//! Quick parts: pieces of text that are kept, each in a file of its own,
//! and what the document says about itself.

use std::fs;
use std::path::{Path, PathBuf};

use ed_model::doc::Doc;
use ed_model::doc_ops::PROPERTY_FIELDS;
use ed_ui::actions::QuickParts;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{App, Context, Entity, Global, Window};

use super::DocumentView;

/// More than anybody finds in a list.
const MOST: usize = 500;
const LONGEST: usize = 80;

/// Where the parts are.
#[derive(Clone, Default)]
struct Folder(Option<PathBuf>);

impl Global for Folder {}

/// Finds the parts that were kept in `data_dir` before.
pub(crate) fn start(data_dir: Option<&Path>, cx: &mut App) {
    cx.set_global(Folder(data_dir.map(|d| d.join("Quick Parts"))));
    relist(cx);
}

/// Shows the ribbon what there is now.
fn relist(cx: &mut App) {
    let folder = cx.try_global::<Folder>().cloned().unwrap_or_default();
    let names = folder.0.as_deref().map(names).unwrap_or_default();
    cx.set_global(QuickParts(names));
}

fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<String> = files
        .filter_map(|f| {
            let path = f.path();
            let is = path.extension()?.eq_ignore_ascii_case("docx");
            let name = path.file_stem()?.to_str()?.to_string();
            // `~$` is a file that Word has open.
            (is && !name.starts_with('~')).then_some(name)
        })
        .take(MOST)
        .collect();
    all.sort_by_key(|n| n.to_lowercase());
    all
}

/// The name as a file can have it.
fn clean(name: &str) -> Result<String, &'static str> {
    let bad = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
    let name: String = name.chars().map(|c| if bad(c) { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(|c| c == '.' || c == ' ' || c == '~');
    let first = name.split('.').next().unwrap_or("").to_uppercase();
    let port = |p: &str| first.strip_prefix(p).is_some_and(|n| n.len() == 1);
    let device = matches!(&*first, "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT");
    match name {
        "" => Err("Write a name for the part."),
        _ if device => Err("Windows keeps this name for itself. Choose another."),
        n if n.chars().count() > LONGEST => Err("The name is too long: 80 letters at most."),
        n => Ok(n.to_string()),
    }
}

fn file(name: &str, cx: &App) -> Option<PathBuf> {
    let folder = cx.try_global::<Folder>()?.0.as_ref()?;
    Some(folder.join(format!("{name}.docx")))
}

fn save(name: &str, part: &Doc, cx: &mut App) -> Result<(), String> {
    let path = file(name, cx).ok_or("There is no folder to keep it in.")?;
    let bytes = ed_docx::save_new(part).map_err(|e| e.to_string())?;
    let written = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&path, bytes));
    relist(cx);
    written.map_err(|e| format!("It could not be saved: {e}"))
}

fn load(name: &str, cx: &App) -> Result<Doc, String> {
    let path = file(name, cx).ok_or("There are no parts.")?;
    let bytes = fs::read(&path).map_err(|e| format!("\u{201C}{name}\u{201D} is not there: {e}"))?;
    let doc = ed_docx::open(&bytes).map_err(|e| format!("The part cannot be read: {e}"))?;
    Ok(doc.0)
}

fn listed(cx: &App) -> Vec<String> {
    let all = cx.try_global::<QuickParts>();
    all.map(|p| p.0.clone()).unwrap_or_default()
}

fn say(title: &'static str, text: String, window: &mut Window, cx: &mut App) {
    Dialog::new(title)
        .rows([Row::note(text)])
        .only_close()
        .open(window, cx);
}

impl DocumentView {
    /// Puts the part with this place in the list at the caret.
    pub(super) fn insert_part(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = listed(cx).get(at).cloned() else {
            return;
        };
        let result = load(&name, cx).and_then(|part| {
            let mut done = false;
            self.word_edit(window, cx, |e| done = e.insert_part(&part));
            match done {
                true => Ok(()),
                false => Err("It cannot stand here.".to_string()),
            }
        });
        if let Err(why) = result {
            relist(cx);
            say("Quick Parts", why, window, cx);
        }
    }

    pub(super) fn ask_save_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let Some(part) = e.copy_part() else {
            let text = "Select the text first that you want to use again, such as an address or \
                        the end of a letter.";
            return say("Save as Quick Part", text.into(), window, cx);
        };
        let name = e.part_name_here();
        let taken = listed(cx);
        let there = move |form: &Form| {
            let name = clean(form.text("name")).unwrap_or_default().to_lowercase();
            taken.iter().any(|t| t.to_lowercase() == name)
        };
        Dialog::new("Save as Quick Part")
            .rows([
                Row::new("Name", Input::text("name", name)),
                Row::note("A part with this name is replaced.").when(there),
                Row::note("It is then in the list below Quick Parts, for every document."),
            ])
            .confirm("Save")
            .on_ok(move |form, _, cx| {
                let name = clean(form.text("name"))?;
                save(&name, &part, cx).map_err(Into::into)
            })
            .open(window, cx);
    }

    pub(super) fn ask_parts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names = listed(cx);
        if names.is_empty() {
            let text = "There are no quick parts yet. Select text that you use often and choose \
                        Save Selection.";
            return say("Quick Parts", text.into(), window, cx);
        }
        let view = cx.entity();
        let chosen = |form: &Form| form.chosen("parts").is_some();
        let again = |form: &mut Form, at: Option<usize>, cx: &mut Context<Form>| {
            form.set_options("parts", listed(cx), at, cx);
        };
        Dialog::new("Quick Parts")
            .rows([
                Row::wide(Input::list("parts", names, None, 200.)),
                Row::new("Name", Input::text("name", "")).when(chosen),
                Row::wides([
                    Input::button("rename", "Rename", move |form, _, cx| {
                        let old = form
                            .chosen("parts")
                            .and_then(|i| listed(cx).get(i).cloned());
                        let Some(old) = old else { return };
                        let result = rename(&old, form.text("name"), cx);
                        let error = result.as_ref().err().cloned();
                        form.set_error(error.map(Into::into), cx);
                        if let Ok(new) = result {
                            let at = listed(cx).iter().position(|n| *n == new);
                            again(form, at, cx);
                        }
                    })
                    .enabled(chosen),
                    Input::button("delete", "Delete", move |form, _, cx| {
                        let old = form
                            .chosen("parts")
                            .and_then(|i| listed(cx).get(i).cloned());
                        let path = old.and_then(|n| file(&n, cx));
                        let Some(path) = path else { return };
                        let error = fs::remove_file(path).err();
                        let error = error.map(|e| format!("It could not be deleted: {e}"));
                        form.set_error(error.map(Into::into), cx);
                        relist(cx);
                        form.set_text("name", "", cx);
                        again(form, None, cx);
                    })
                    .enabled(chosen),
                ]),
            ])
            .on_change(|form, id, _, cx| {
                if id == "parts" {
                    let name = form
                        .chosen("parts")
                        .and_then(|i| listed(cx).get(i).cloned());
                    form.set_text("name", &name.unwrap_or_default(), cx);
                }
            })
            .confirm("Insert")
            .on_ok(move |form, window, cx| {
                let at = form.chosen("parts").ok_or("Choose a part from the list.")?;
                view.update(cx, |v, cx| v.insert_part(at, window, cx));
                Ok(())
            })
            .open(window, cx);
    }

    /// Puts a field that shows the title, the author and so on; asks for
    /// the text when the document has none yet.
    pub(super) fn insert_property(&mut self, at: usize, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(e), Some((name, code))) = (self.word(), PROPERTY_FIELDS.get(at)) else {
            return;
        };
        match e.doc().property_text(code).filter(|t| !t.is_empty()) {
            Some(_) => {
                self.word_edit(w, cx, |e| {
                    e.insert_property(code, None);
                });
            }
            None => {
                let view: Entity<Self> = cx.entity();
                Dialog::new(format!("{name} of the Document"))
                    .rows([
                        Row::new(*name, Input::text("text", "")),
                        Row::note(
                            "Change it later on the File page, below Info; the text follows.",
                        ),
                    ])
                    .confirm("Insert")
                    .on_ok(move |form, window, cx| {
                        let text = form.text("text").trim().to_string();
                        if text.is_empty() {
                            return Err("Write something to show.".into());
                        }
                        view.update(cx, |v, cx| {
                            v.word_edit(window, cx, |e| {
                                e.insert_property(code, Some(&text));
                            });
                        });
                        Ok(())
                    })
                    .open(w, cx);
            }
        }
    }
}

fn rename(old: &str, new: &str, cx: &mut App) -> Result<String, String> {
    let new = clean(new)?;
    let (from, to) = (file(old, cx), file(&new, cx));
    let (Some(from), Some(to)) = (from, to) else {
        return Err("There is no folder to keep it in.".into());
    };
    let other = new.to_lowercase() != old.to_lowercase();
    if other && to.exists() {
        return Err("There is a part with this name.".into());
    }
    let done = fs::rename(from, to);
    relist(cx);
    done.map_err(|e| format!("It could not be renamed: {e}"))?;
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_files_can_have() {
        assert_eq!(clean(" My: address? "), Ok("My address".into()));
        assert_eq!(clean("हाम्रो ठेगाना"), Ok("हाम्रो ठेगाना".into()));
        assert_eq!(clean("..\\..\\x"), Ok(".. x".into()));
        for bad in ["", " . ", "con", "Com1.a", "LPT9"] {
            assert!(clean(bad).is_err(), "{bad}");
        }
        assert!(clean(&"a".repeat(81)).is_err());
        assert!(clean("Common").is_ok());
    }

    #[test]
    fn the_ribbon_names_the_properties() {
        assert_eq!(PROPERTY_FIELDS.map(|f| f.0), ed_ui::actions::PROPERTIES);
    }

    #[test]
    fn only_documents_are_listed() {
        let dir = std::env::temp_dir().join(format!("nexis-parts-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for f in ["b.docx", "A.DOCX", "~$b.docx", "c.txt"] {
            fs::write(dir.join(f), b"").unwrap();
        }
        assert_eq!(names(&dir), ["A", "b"]);
        assert!(names(&dir.join("none")).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
