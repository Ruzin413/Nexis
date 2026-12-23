//! The look for new documents, set with Set as Default on the Design tab: a
//! document without text in the app's data folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ed_model::doc::Doc;
use ed_ui::settings::Preferences;

use crate::files::disk;
use crate::files::word_file::{WordFile, read_docx};
use crate::preferences::put_letters;

const FILE: &str = "New document.docx";

struct Chosen {
    path: PathBuf,
    look: Option<Arc<Doc>>,
}

static CHOSEN: Mutex<Option<Chosen>> = Mutex::new(None);

/// Reads what was chosen; without a folder nothing can be.
pub(crate) fn start(folder: Option<&Path>) {
    let chosen = folder.map(|f| {
        let path = f.join(FILE);
        let bytes = disk::read(&path).ok();
        let read = bytes.and_then(|b| read_docx(&b).ok());
        Chosen {
            look: read.map(|(doc, _)| Arc::new(doc)),
            path,
        }
    });
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = chosen;
}

fn look() -> Option<Arc<Doc>> {
    let chosen = CHOSEN.lock().unwrap_or_else(PoisonError::into_inner);
    chosen.as_ref()?.look.clone()
}

pub(super) fn is_chosen() -> bool {
    look().is_some()
}

/// Gives a new document the look that was chosen. False: none was.
pub(crate) fn dress(doc: &mut Doc) -> bool {
    let look = look();
    if let Some(look) = &look {
        take_look(doc, look);
    }
    look.is_some()
}

fn take_look(doc: &mut Doc, from: &Doc) {
    doc.theme = from.theme.clone();
    doc.defaults = from.defaults.clone();
    doc.styles = from.styles.clone();
    // Headings may have numbers.
    doc.numbering = from.numbering.clone();
}

/// Makes the look of `doc` that of new documents, or, with `None`, the one
/// Nexis comes with and that the settings name.
pub(super) fn choose(doc: Option<&Doc>) -> Result<(), String> {
    let mut chosen = CHOSEN.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(chosen) = chosen.as_mut() else {
        return Err("Nexis has no folder to keep it in.".into());
    };
    let Some(doc) = doc else {
        if chosen.path.exists() {
            std::fs::remove_file(&chosen.path).map_err(|e| e.to_string())?;
        }
        chosen.look = None;
        return Ok(());
    };
    let mut look = ed_docx::blank();
    take_look(&mut look, doc);
    let bytes = WordFile::new().snapshot(&look).encode()?;
    // As it is after the next start.
    let (look, _) = read_docx(&bytes)?;
    disk::replace_safely(&chosen.path, &bytes, &mut disk::RealIo).map_err(|e| e.to_string())?;
    chosen.look = Some(Arc::new(look));
    Ok(())
}

/// The settings name another font or size for new documents: that is newer
/// than the look chosen before.
pub(crate) fn letters_changed(p: &Preferences) {
    if let Some(mut look) = look().map(Arc::unwrap_or_clone) {
        put_letters(&mut look, p);
        // When it cannot be written, the old one is there at the next start.
        let _ = choose(Some(&look));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::doc::THEMES;

    #[test]
    fn a_new_document_takes_the_look_and_nothing_else() {
        let mut from = ed_docx::blank();
        from.theme = from.theme.with_all(&THEMES[4]);
        from.defaults.chars.size = Some(28);
        let id = from.style_named("Title").unwrap().id.clone();
        from.styles.get_mut(&id).unwrap().chars.bold = Some(true);
        from.page.landscape = true;
        let mut new = ed_docx::blank();
        take_look(&mut new, &from);
        assert_eq!(new.theme.name, THEMES[4].name);
        assert_eq!(new.style_named("Title").unwrap().chars.bold, Some(true));
        assert_eq!(new.defaults.chars.size, Some(28));
        assert_eq!(new.page, ed_docx::blank().page);
        assert!(crate::preferences::is_blank(&new));
    }
}
