//! Templates: new files made from them, opening them, and the open file as a
//! template of the user's own.

use ed_slides::template::{About, TemplateId, ours};
use ed_ui::shell::TemplateCommand;

use super::info::{put, read_as};
use super::*;
use crate::files::templates::{self, Made};
use crate::files::{form, word_file::WordFile};
use crate::gallery::shelf;

/// Where the user's own templates are.
pub(super) fn folder(prefs: &Preferences) -> PathBuf {
    prefs.templates.clone().unwrap_or_else(shelf::usual_folder)
}

pub(super) async fn run(
    this: &WeakEntity<Files>,
    command: TemplateCommand,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    match command {
        TemplateCommand::Use { id, set } => make(this, TemplateId(id), set, cx).await,
        TemplateCommand::Edit(path) => edit(this, path, cx).await,
        TemplateCommand::Keep => keep(this, cx).await,
        TemplateCommand::Folder => choose_folder(this, cx).await,
    }
}

/// A new file from the template with this id.
async fn make(
    this: &WeakEntity<Files>,
    id: TemplateId,
    set: usize,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let (blank, folder) = this
        .update(cx, |this, _| {
            (preferences::blank_word(&this.prefs), folder(&this.prefs))
        })
        .ok()?;
    let made = cx
        .background_executor()
        .spawn(async move { read(&id, set, blank, &folder) })
        .await;
    match made {
        Ok((kind, read)) => put(this, kind, read, None, cx).await,
        Err(why) => {
            let title = "The template could not be used";
            tell(cx, PromptLevel::Warning, title, &why).await;
            Some(())
        }
    }
}

fn read(
    id: &TemplateId,
    set: usize,
    blank: ed_model::doc::Doc,
    folder: &Path,
) -> Result<(Kind, Read), String> {
    if let Some(recipe) = ours::find(id) {
        let made = shelf::made(recipe, set)?;
        let link = SlidesFile::made(made.file);
        return Ok((
            Kind::Presentation,
            Read::Slides(Box::new((made.pres, link))),
        ));
    }
    if let Some(number) = shelf::text_number(id) {
        return Ok(match templates::make(number, blank, crate::shaper)? {
            Made::Word(doc) => (Kind::Word, Read::Word(Box::new((doc, WordFile::new())))),
            Made::Sheet(book) => {
                let link = SheetFile::new(&book);
                (Kind::Excel, Read::Sheet(Box::new((book, link))))
            }
        });
    }
    let all = shelf::AllTemplates {
        folder: folder.to_path_buf(),
        open: None,
    };
    let path = all.path(id).ok_or("It is not there any more.")?;
    let kind = form::template_kind(&path).ok_or("It is not a template.")?;
    let bytes = disk::read(&path).map_err(|e| e.to_string())?;
    let bytes = form::converted(&bytes, false)?;
    Ok((kind, parse(kind, &bytes)?))
}

fn parse(kind: Kind, bytes: &[u8]) -> Result<Read, String> {
    match kind {
        Kind::Word => word_file::read_docx(bytes).map(|r| Read::Word(Box::new(r))),
        Kind::Excel => sheet_file::read_xlsx(bytes).map(|r| Read::Sheet(Box::new(r))),
        Kind::Presentation => slides_file::read_pptx(bytes).map(|r| Read::Slides(Box::new(r))),
        Kind::Pdf => Err("A PDF file is only read.".into()),
    }
}

async fn plain(kind: Kind, path: PathBuf, cx: &mut AsyncWindowContext) -> Result<Read, String> {
    let bytes = cx
        .background_executor()
        .spawn(async move {
            let bytes = disk::read(&path).map_err(|e| e.to_string())?;
            form::converted(&bytes, false)
        })
        .await?;
    read_as(kind, bytes, cx).await
}

/// Opens a template as a new file without a name, as Office does.
pub(super) async fn open_new(
    this: &WeakEntity<Files>,
    kind: Kind,
    path: PathBuf,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    match plain(kind, path.clone(), cx).await {
        Ok(read) => put(this, kind, read, None, cx).await,
        Err(why) => {
            let title = format!("{} could not be opened", file_name(&path));
            tell(cx, PromptLevel::Critical, &title, &why).await;
            Some(())
        }
    }
}

/// Opens the template itself: saving changes it.
async fn edit(this: &WeakEntity<Files>, path: PathBuf, cx: &mut AsyncWindowContext) -> Option<()> {
    let kind = form::template_kind(&path)?;
    let read = match plain(kind, path.clone(), cx).await {
        Ok(read) => read,
        Err(why) => {
            let title = format!("{} could not be opened", file_name(&path));
            tell(cx, PromptLevel::Critical, &title, &why).await;
            return Some(());
        }
    };
    if !confirm(this, cx, replacing(kind)).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        let stamp = disk::stamp(&path).ok().flatten();
        match read {
            Read::Sheet(r) => this.install(r.0, r.1.opened(path, stamp), cx),
            Read::Word(r) => this.install_word(r.0, r.1.opened(path, stamp), false, cx),
            Read::Slides(r) => this.install_slides(r.0, r.1.opened(path, stamp), false, cx),
            Read::Pdf(_) | Read::Locked => {}
        }
        this.shell
            .update(cx, |s, cx| s.show_editor(kind, window, cx));
        this.update_title(window, cx);
    })
    .ok()
}

/// Asks what the open file is to be called as a template, and keeps it.
async fn keep(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    let files = this.clone();
    this.update_in(cx, |this, window, cx| {
        let shell = this.shell.read(cx);
        let kind = shell.kind();
        if shell.is_home() || kind == Kind::Pdf {
            let notice = "Open a document, a workbook or a presentation first.";
            this.shell
                .update(cx, |s, cx| s.set_notice(Some(notice.into()), cx));
            return;
        }
        let name = this.name(kind);
        let stem = Path::new(&name).file_stem().unwrap_or_default();
        let about = About {
            name: stem.to_string_lossy().into_owned(),
            ..About::default()
        };
        let title = "Save as Template";
        gallery::ask_about(title, about, window, cx, move |about, cx| {
            let _ = files.update(cx, |this, cx| this.keep_as(kind, about, cx));
        });
    })
    .ok()
}

impl Files {
    fn keep_as(&mut self, kind: Kind, about: About, cx: &mut Context<Self>) {
        let snapshot = match kind {
            Kind::Excel => {
                let book = self.sheet.read(cx).book();
                self.link.snapshot(book).map(recovery::Snapshot::from)
            }
            Kind::Word => match self.document.read(cx).word() {
                Some(e) => Ok(self.word.snapshot(e.doc()).into()),
                None => return,
            },
            Kind::Presentation => {
                let pres = self.slides.read(cx).editor().presentation();
                Ok(self.deck.snapshot(pres).into())
            }
            Kind::Pdf => return,
        };
        let folder = folder(&self.prefs);
        cx.spawn(async move |this, cx| {
            let work = cx.background_executor().spawn(async move {
                let bytes = snapshot?.encode()?;
                shelf::keep(&folder, kind, &bytes, &about)
            });
            let kept = work.await;
            let _ = this.update(cx, |this, cx| {
                let notice = match kept {
                    Ok(path) => format!("The template is kept: {}", path.display()),
                    Err(why) => format!("The template was not kept. {why}"),
                };
                this.shell
                    .update(cx, |s, cx| s.set_notice(Some(notice.into()), cx));
                this.reload_templates(cx);
            });
        })
        .detach();
    }

    fn reload_templates(&mut self, cx: &mut Context<Self>) {
        let folder = folder(&self.prefs);
        for open in &self.windows {
            open.templates().update(cx, |g, cx| {
                g.set_folder(folder.clone(), cx);
                g.reload(cx);
            });
        }
    }
}

/// Asks for the folder of the user's own templates.
async fn choose_folder(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    let picked = cx
        .update(|_, cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Choose".into()),
            })
        })
        .ok()?
        .await
        .ok()?;
    let chosen = picked.ok().flatten()?.into_iter().next()?;
    this.update_in(cx, |this, window, cx| {
        let prefs = Preferences {
            templates: Some(chosen),
            ..this.prefs.clone()
        };
        let settings = this.shell.read(cx).settings();
        settings.update(cx, |s, cx| s.set_preferences(prefs.clone(), cx));
        this.set_preferences(prefs, window, cx);
        this.reload_templates(cx);
    })
    .ok()
}
