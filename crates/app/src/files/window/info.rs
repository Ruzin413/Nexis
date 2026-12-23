//! The Info page of the File tab: what the file is, its properties and its
//! earlier versions, and new files made from old ones.

use ed_model::doc_ops::DocOp;
use ed_ui::shell::file_page::{FileInfo, FileProperties, VersionRow};
use gpui::SharedString;

use super::*;
use crate::files::templates::{self, Made};

/// "1,204"
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "24 KB"; small files are not zero.
fn size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} bytes"),
        1024..=1_048_575 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

/// "Today, 14:05", "Yesterday, 09:10" or "2026-12-03, 17:20".
fn moment(ms: i64, now: i64) -> String {
    let day = |ms| ed_store::local_time(ms).map(|t| t.date);
    let Some(t) = ed_store::local_time(ms) else {
        return ago(now, ms);
    };
    let date = match () {
        _ if day(now).as_ref() == Some(&t.date) => "Today".to_owned(),
        _ if day(now - 86_400_000).as_ref() == Some(&t.date) => "Yesterday".to_owned(),
        _ => t.date,
    };
    format!("{date}, {}", t.time)
}

fn fact(label: &'static str, value: String) -> (SharedString, SharedString) {
    (label.into(), value.into())
}

impl Files {
    /// Fills the Info page for the file that is shown.
    pub(super) fn show_info(&mut self, cx: &mut Context<Self>) {
        let kind = self.shell.read(cx).kind();
        let path = self.path(kind).map(Path::to_path_buf);
        let now = now_ms();
        let mut facts = vec![fact(
            "Kind",
            match kind {
                Kind::Word => "Word document (.docx)",
                Kind::Excel => "Excel workbook (.xlsx)",
                Kind::Presentation => "PowerPoint presentation (.pptx)",
                Kind::Pdf => "PDF file (.pdf)",
            }
            .into(),
        )];
        if let Some(meta) = path.as_ref().and_then(|p| std::fs::metadata(p).ok()) {
            facts.push(fact("Size", size(meta.len())));
            if let Ok(t) = meta.modified() {
                facts.push(fact("Saved last", moment(disk::unix_ms(t), now)));
            }
            if let Ok(t) = meta.created() {
                facts.push(fact("Created", moment(disk::unix_ms(t), now)));
            }
        }
        let mut properties = None;
        match kind {
            Kind::Word => self.document.update(cx, |d, _| {
                let Some(e) = d.word_mut() else { return };
                facts.push(fact("Pages", grouped(e.page_info().1 as u64)));
                facts.push(fact("Words", grouped(e.word_count() as u64)));
                let p = &e.doc().properties;
                properties = Some(FileProperties {
                    title: p.title.clone(),
                    subject: p.subject.clone(),
                    author: p.author.clone(),
                    keywords: p.keywords.clone(),
                    category: p.category.clone(),
                    comments: p.comments.clone(),
                });
                if !p.last_author.is_empty() {
                    facts.push(fact("Changed last by", p.last_author.clone()));
                }
            }),
            Kind::Excel => {
                let sheets = self.sheet.read(cx).book().sheet_count();
                facts.push(fact("Sheets", grouped(sheets as u64)));
            }
            Kind::Presentation => {
                let slides = self
                    .slides
                    .read(cx)
                    .editor()
                    .presentation()
                    .slide_ids()
                    .len();
                facts.push(fact("Slides", grouped(slides as u64)));
            }
            Kind::Pdf => {}
        }
        let versions = match (&path, self.store.lock()) {
            (Some(path), Ok(store)) if kind != Kind::Pdf => {
                store.versions(&path.to_string_lossy()).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let info = FileInfo {
            name: self.name(kind).into(),
            folder: path
                .as_deref()
                .and_then(Path::parent)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into(),
            facts,
            properties,
            versions: versions
                .into_iter()
                .map(|v| VersionRow {
                    id: v.id,
                    when: moment(v.saved_at, now).into(),
                    size: size(v.size).into(),
                })
                .collect(),
        };
        self.shell.update(cx, |s, cx| s.set_file_info(info, cx));
    }

    pub(super) fn set_properties(&mut self, to: FileProperties, cx: &mut Context<Self>) {
        self.document.update(cx, |d, cx| {
            if let Some(e) = d.word_mut() {
                let mut p = e.doc().properties.clone();
                p.title = to.title;
                p.subject = to.subject;
                p.author = to.author;
                p.keywords = to.keywords;
                p.category = to.category;
                p.comments = to.comments;
                let _ = e.apply_ops("Properties", vec![DocOp::SetProperties(Box::new(p))]);
                cx.notify();
            }
        });
    }

    /// Before a file is written over: what is in it now is kept, unless it
    /// is there already.
    pub(super) fn keep_version(&mut self, path: &Path) {
        // Taken before the save, written after it on the autosave's thread.
        let Ok(Some(stamp)) = disk::stamp(path) else {
            return;
        };
        if let Ok(bytes) = disk::read(path) {
            self.autosaver.send(Job::Version {
                path: path.to_string_lossy().into_owned(),
                bytes,
                at: stamp.modified_ms.unwrap_or_else(now_ms),
            });
        }
    }
}

/// Reads the bytes of a file of this kind, off the window's thread.
async fn read_as(kind: Kind, bytes: Vec<u8>, cx: &AsyncWindowContext) -> Result<Read, String> {
    cx.background_executor()
        .spawn(async move {
            match kind {
                Kind::Word => word_file::read_docx(&bytes).map(|r| Read::Word(Box::new(r))),
                Kind::Excel => sheet_file::read_xlsx(&bytes).map(|r| Read::Sheet(Box::new(r))),
                Kind::Presentation => {
                    slides_file::read_pptx(&bytes).map(|r| Read::Slides(Box::new(r)))
                }
                Kind::Pdf => Err("a PDF file is only read".into()),
            }
        })
        .await
}

/// Puts `read` in the window as work that was not saved: under the name of
/// `path`, or without a name.
async fn put(
    this: &WeakEntity<Files>,
    kind: Kind,
    read: Read,
    path: Option<PathBuf>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    if !confirm(this, cx, replacing(kind)).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        let stamp = path.as_deref().and_then(|p| disk::stamp(p).ok().flatten());
        let old = path.is_some();
        match read {
            Read::Sheet(read) => {
                let (mut book, mut link) = *read;
                if let Some(path) = path {
                    link = link.opened(path, stamp);
                }
                if old {
                    book.mark_unsaved();
                }
                this.install(book, link, cx);
            }
            Read::Word(read) => {
                let (doc, mut link) = *read;
                if let Some(path) = path {
                    link = link.opened(path, stamp);
                }
                this.install_word(doc, link, old, cx);
            }
            Read::Slides(read) => {
                let (pres, mut link) = *read;
                if let Some(path) = path {
                    link = link.opened(path, stamp);
                }
                this.install_slides(pres, link, old, cx);
            }
            Read::Pdf(_) | Read::Locked => {}
        }
        this.shell
            .update(cx, |s, cx| s.show_editor(kind, window, cx));
    })
    .ok()
}

/// Opens an earlier version of the file shown: as a copy without a name, or
/// in the place of what is there now. Nothing is written until the user
/// saves.
pub(super) async fn open_version(
    this: &WeakEntity<Files>,
    id: i64,
    copy: bool,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let (kind, path, bytes) = this
        .update(cx, |this, cx| {
            let kind = this.shell.read(cx).kind();
            let bytes = this
                .store
                .lock()
                .ok()
                .and_then(|s| s.version_bytes(id).ok().flatten());
            (kind, this.path(kind).map(Path::to_path_buf), bytes)
        })
        .ok()?;
    let read = match bytes {
        Some(bytes) => read_as(kind, bytes, cx).await,
        None => Err("It is not there any more.".into()),
    };
    match read {
        Ok(read) => put(this, kind, read, path.filter(|_| !copy), cx).await,
        Err(why) => {
            tell(
                cx,
                PromptLevel::Warning,
                "This version could not be opened",
                &why,
            )
            .await;
            Some(())
        }
    }
}

/// A new file from the template with this number.
pub(super) async fn new_template(
    this: &WeakEntity<Files>,
    number: usize,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let blank = this
        .update(cx, |this, _| preferences::blank_word(&this.prefs))
        .ok()?;
    let made = cx
        .background_executor()
        .spawn(async move { templates::make(number, blank, crate::shaper) })
        .await;
    let (kind, read) = match made {
        Ok(Made::Word(doc)) => (Kind::Word, Read::Word(Box::new((doc, WordFile::new())))),
        Ok(Made::Sheet(book)) => {
            let link = SheetFile::new(&book);
            (Kind::Excel, Read::Sheet(Box::new((book, link))))
        }
        Ok(Made::Slides(pres)) => {
            let link = slides_file::blank().1;
            (Kind::Presentation, Read::Slides(Box::new((pres, link))))
        }
        Err(why) => {
            tell(
                cx,
                PromptLevel::Warning,
                "The template could not be used",
                &why,
            )
            .await;
            return Some(());
        }
    };
    put(this, kind, read, None, cx).await
}

/// A new file with the content of one the user chooses.
pub(super) async fn new_from(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    let picked = cx
        .update(|_, cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Use".into()),
            })
        })
        .ok()?
        .await
        .ok()?;
    let path = match picked {
        Ok(Some(paths)) => paths.into_iter().next()?,
        Ok(None) => return Some(()),
        Err(e) => {
            let title = "The dialog to choose a file did not work";
            tell(
                cx,
                PromptLevel::Critical,
                title,
                &ed_ui::outside::no_dialog(&e),
            )
            .await;
            return Some(());
        }
    };
    let kind = match disk::kind_of(&path) {
        FileKind::Docx => Kind::Word,
        FileKind::Xlsx => Kind::Excel,
        FileKind::Pptx => Kind::Presentation,
        _ => {
            let title = format!("{} cannot be used for a new file", file_name(&path));
            let detail = "Choose a Word document (.docx), an Excel workbook (.xlsx) or a \
                          PowerPoint presentation (.pptx).";
            tell(cx, PromptLevel::Info, &title, detail).await;
            return Some(());
        }
    };
    let reading = path.clone();
    let bytes = cx
        .background_executor()
        .spawn(async move { disk::read(&reading).map_err(|e| e.to_string()) })
        .await;
    let read = match bytes {
        Ok(bytes) => read_as(kind, bytes, cx).await,
        Err(e) => Err(e),
    };
    match read {
        Ok(read) => put(this, kind, read, None, cx).await,
        Err(why) => {
            let title = format!("{} could not be opened", file_name(&path));
            tell(cx, PromptLevel::Critical, &title, &why).await;
            Some(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_sizes_and_times_read_well() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1204), "1,204");
        assert_eq!(grouped(1_000_000), "1,000,000");
        assert_eq!(size(12), "12 bytes");
        assert_eq!(size(1025), "2 KB");
        assert_eq!(size(3 << 20), "3.0 MB");
        let now = 1_766_400_000_000;
        assert!(moment(now, now).starts_with("Today, "));
        assert!(moment(now - 86_400_000, now).starts_with("Yesterday, "));
        assert!(moment(now - 9 * 86_400_000, now).starts_with("2025-12-1"));
    }
}
