//! Files in a document and lines for signatures.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_editor::rich::{Drawn, ObjectSort};
use ed_model::doc::{Media, SignatureLine, Stands, embedded_ending, embedded_kind};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{AsyncWindowContext, Context, PathPromptOptions, PromptLevel, Window};

use super::DocumentView;
use super::objects_drawn::{file_icon, signature};
use crate::files::disk;

/// Bytes of one file at most.
const LARGEST: usize = 256 << 20;
/// What Windows keeps in a compound file.
const PACKED: &str = "application/vnd.openxmlformats-officedocument.oleObject";

/// How a document keeps a file: its program and its bytes.
fn packed(name: &str, bytes: Vec<u8>) -> (&'static str, Media) {
    let ending = name.rsplit_once('.').map_or("", |n| n.1);
    // Every new file of Office is a zip archive; one with a password is not.
    let known = embedded_kind(ending).filter(|_| bytes.starts_with(b"PK"));
    match known {
        Some((program, kind)) => (
            program,
            Media {
                content_type: kind.into(),
                bytes: Arc::from(bytes),
            },
        ),
        None => (
            ed_docx::PACKAGE,
            Media {
                content_type: PACKED.into(),
                bytes: Arc::from(ed_docx::wrap_file(name, &bytes)),
            },
        ),
    }
}

/// The name and the bytes of a file that a document keeps so.
fn unpacked(about: &str, file: &Media) -> Option<(String, Vec<u8>)> {
    if let Some(ending) = embedded_ending(&file.content_type) {
        let fits = Path::new(about)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ending));
        let name = match fits {
            true => about.to_string(),
            false => format!("Object.{ending}"),
        };
        return Some((safe_name(&name), file.bytes.to_vec()));
    }
    let (name, bytes) = ed_docx::unwrap_file(&file.bytes)?;
    Some((safe_name(&name), bytes))
}

/// Only a name, whatever a file says: no folders, and none that Windows
/// refuses.
fn safe_name(name: &str) -> String {
    let bad = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    let clean: String = name
        .chars()
        .map(|c| if bad(c) { '_' } else { c })
        .take(120)
        .collect();
    match clean.trim_matches([' ', '.']) {
        "" => "Object".into(),
        s => s.to_string(),
    }
}

/// `{XXXXXXXX-XXXX-4XXX-XXXX-XXXXXXXXXXXX}`, another one each time.
fn new_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let part = || RandomState::new().hash_one(std::time::SystemTime::now());
    let (a, b) = (part(), part());
    format!(
        "{{{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}}}",
        a >> 32,
        a >> 16 & 0xFFFF,
        a & 0xFFF,
        b >> 48 & 0x3FFF | 0x8000,
        b & 0xFFFF_FFFF_FFFF
    )
}

async fn ask(
    cx: &mut AsyncWindowContext,
    title: &str,
    detail: &str,
    answers: &[&str],
) -> Option<usize> {
    let level = PromptLevel::Info;
    let answer = cx.update(|window, cx| window.prompt(level, title, Some(detail), answers, cx));
    answer.ok()?.await.ok()
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let done = disk::replace_safely(path, bytes, &mut disk::RealIo);
    done.map(drop).map_err(|e| e.to_string())
}

/// A folder of its own for a copy to look at.
fn put_aside(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let root = std::env::temp_dir().join("Nexis objects");
    let mut free = (1..10_000).map(|n| root.join(n.to_string()));
    let folder = free.find(|f| !f.exists()).ok_or("There are too many.")?;
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(name);
    write(&path, bytes)?;
    Ok(path)
}

impl DocumentView {
    /// Asks for a file and puts it into the document.
    pub(super) fn ask_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let name = name.unwrap_or_default();
            let read = cx.background_executor().spawn({
                let name = name.clone();
                async move {
                    let bytes = disk::read(&path).map_err(|e| e.to_string())?;
                    if bytes.len() > LARGEST {
                        return Err("It is larger than 256 MB.".to_string());
                    }
                    Ok(packed(&name, bytes))
                }
            });
            match read.await {
                Ok((program, file)) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.word_edit(window, cx, |e| {
                            let icon = file_icon(&name, e.shaper());
                            e.insert_file(icon, &name, program, file);
                        });
                    });
                }
                Err(why) => {
                    ask(cx, "The file was not inserted", &why, &["OK"]).await;
                }
            }
        })
        .detach();
    }

    /// Opens what the selected picture stands for; `false` when it is only a
    /// picture.
    pub(super) fn open_special(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.word().and_then(|e| e.selected_stands()) {
            Some((Stands::Signature(_), _)) => self.ask_signature(window, cx),
            Some((Stands::File(_), _)) => self.open_file(window, cx),
            None => return false,
        }
        true
    }

    /// Word shows a file in its place; here a copy of it is opened or saved.
    pub(super) fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let Some((Stands::File(f), about)) = e.selected_stands() else {
            return;
        };
        let Some(file) = e.doc().media.get(&f.file).cloned() else {
            return;
        };
        let about = about.to_string();
        cx.spawn_in(window, async move |_, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { unpacked(&about, &file) });
            let Some((name, bytes)) = read.await else {
                let why = "It belongs to a program whose objects only that program can open.";
                ask(cx, "Nexis cannot open this object", why, &["OK"]).await;
                return;
            };
            let detail = "A copy is opened: changes to it do not come back into this document. Open files only from people you trust.";
            let answers = ["Open", "Save As…", "Cancel"];
            let done = match ask(cx, &format!("Open {name}?"), detail, &answers).await {
                Some(0) => {
                    let put = cx
                        .background_executor()
                        .spawn(async move { put_aside(&name, &bytes) });
                    match put.await {
                        Ok(path) => {
                            let _ = cx.update(|_, cx| cx.open_with_system(&path));
                            Ok(())
                        }
                        Err(why) => Err(why),
                    }
                }
                Some(1) => {
                    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
                    let home = home.map(|h| h.join("Documents")).unwrap_or_default();
                    let to = cx.update(|_, cx| cx.prompt_for_new_path(&home, Some(&name)));
                    let Ok(to) = to else { return };
                    let Ok(Ok(Some(path))) = to.await else {
                        return;
                    };
                    let write = async move { write(&path, &bytes) };
                    cx.background_executor().spawn(write).await
                }
                _ => return,
            };
            if let Err(why) = done {
                ask(cx, "The file could not be written", &why, &["OK"]).await;
            }
        })
        .detach();
    }

    /// Asks who is to sign: a new line, or other words for the selected one.
    pub(super) fn ask_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let old = match e.selected_stands() {
            Some((Stands::Signature(l), _)) => Some(l.clone()),
            _ => None,
        };
        let is_new = old.is_none();
        let old = old.unwrap_or_else(|| SignatureLine {
            id: new_id(),
            comments: true,
            date: true,
            ..SignatureLine::default()
        });
        let view = cx.entity();
        Dialog::new("Signature Line")
            .rows([
                Row::new("Who signs", Input::text("signer", old.signer.clone())),
                Row::new("Title", Input::text("title", old.title.clone())),
                Row::new("Email", Input::text("email", old.email.clone())),
                Row::new(
                    "Instructions",
                    Input::text("words", old.instructions.clone()),
                ),
                Row::wide(Input::check(
                    "comments",
                    "A comment can be added while signing",
                    old.comments,
                )),
                Row::wide(Input::check(
                    "date",
                    "Show the date beside the signature",
                    old.date,
                )),
            ])
            .on_ok(move |form, window, cx| {
                let text = |id| form.text(id).trim().to_string();
                let line = SignatureLine {
                    signer: text("signer"),
                    title: text("title"),
                    email: text("email"),
                    instructions: text("words"),
                    comments: form.is_on("comments"),
                    date: form.is_on("date"),
                    id: old.id.clone(),
                };
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        let drawn: Drawn = signature(&line, e.shaper());
                        match is_new {
                            true => e.insert_signature(drawn, line),
                            false => e.change_signature(drawn, line),
                        };
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Charts, files and lines for signatures stand upright.
    pub(super) fn can_turn(&self) -> bool {
        let sort = self.word().and_then(|e| e.object_sort());
        !matches!(sort, Some(ObjectSort::Chart | ObjectSort::Special))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_come_back_as_they_were() {
        for (name, bytes, program) in [
            ("कागज.xlsx", b"PK\x03\x04book".to_vec(), "Excel.Sheet.12"),
            ("locked.xlsx", b"\xD0\xCFlocked".to_vec(), "Package"),
            ("चिठी.txt", "नमस्ते".as_bytes().to_vec(), "Package"),
        ] {
            let (found, file) = packed(name, bytes.clone());
            assert_eq!(found, program);
            assert_eq!(unpacked(name, &file), Some((name.to_string(), bytes)));
        }
        // Another program wrote no name.
        let (_, book) = packed("a.xlsx", b"PK".to_vec());
        assert_eq!(unpacked("Object 1", &book).unwrap().0, "Object.xlsx");
    }

    #[test]
    fn names_lead_to_no_other_folder() {
        assert_eq!(safe_name("..\\..\\run.exe"), "_.._run.exe");
        assert_eq!(safe_name("C:/a?.txt"), "C__a_.txt");
        assert_eq!(safe_name(" .. "), "Object");
    }

    #[test]
    fn every_line_has_an_id_of_its_own() {
        let (a, b) = (new_id(), new_id());
        assert_ne!(a, b);
        assert_eq!(a.len(), 38);
        assert_eq!(&a[14..16], "-4");
    }
}
