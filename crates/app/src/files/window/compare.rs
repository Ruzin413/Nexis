//! Compares or combines the open document with another file, off the
//! window's thread. The result is a new document with tracked changes; both
//! files stay as they are.

use ed_model::doc::{Doc, Revision};
use ed_ui::actions::CompareWith;

use super::*;

/// The document with what tells the two versions apart as tracked changes,
/// and the file its saves start from.
fn compared(
    open: Doc,
    link: WordFile,
    other: (Doc, WordFile),
    with: CompareWith,
    by: &Revision,
) -> (Doc, WordFile) {
    match with {
        CompareWith::Older => (open.compared_with(&other.0, by), link),
        CompareWith::Newer => (other.0.compared_with(&open, by), other.1),
        CompareWith::Combine => (open.combined_with(&other.0, by), link),
    }
}

pub(super) async fn compare(
    this: &WeakEntity<Files>,
    with: CompareWith,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let prompt = match with {
        CompareWith::Combine => "Combine",
        _ => "Compare",
    };
    let picked = cx
        .update(|_, cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(prompt.into()),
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
    let name = file_name(&path);
    if disk::kind_of(&path) != FileKind::Docx {
        let title = format!("{name} is not a Word document");
        let detail = "Choose a .docx file to compare this document with.";
        tell(cx, PromptLevel::Info, &title, detail).await;
        return Some(());
    }
    let (open, link, by) = this
        .update(cx, |this, cx| {
            let text = format!("Comparing with {name}\u{2026}");
            this.busy(Some(text), cx);
            let e = this.document.read(cx).word()?;
            Some((e.doc().clone(), this.word.derived(), e.signature()))
        })
        .ok()??;
    let read = cx
        .background_executor()
        .spawn(async move {
            let bytes = disk::read(&path).map_err(|e| e.to_string())?;
            let (other, other_link) = word_file::read_docx(&bytes)?;
            let result = compared(open, link, (other, other_link), with, &by);
            let changes = result.0.changes().len();
            Ok::<_, String>((result, changes))
        })
        .await;
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let ((doc, link), changes) = match read {
        Ok(read) => read,
        Err(why) => {
            let title = format!("{name} could not be read");
            tell(cx, PromptLevel::Critical, &title, &why).await;
            return Some(());
        }
    };
    if changes == 0 {
        let title = "The two documents say the same";
        let detail = format!("There is no difference between this document and {name}.");
        tell(cx, PromptLevel::Info, title, &detail).await;
        return Some(());
    }
    if !confirm(this, cx, replacing(Kind::Word)).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        this.install_word(doc, link, true, cx);
        this.shell
            .update(cx, |s, cx| s.show_editor(Kind::Word, window, cx));
        this.document
            .update(cx, |d, cx| d.show_all_changes(window, cx));
        this.update_title(window, cx);
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../docx/tests/data/word.docx");

    /// Whatever the order, accepting gives the newer text, rejecting the
    /// older, and the result can be written and read.
    #[test]
    fn the_result_is_a_document_that_can_be_saved() {
        let read = || word_file::read_docx(&std::fs::read(WORD).unwrap()).unwrap();
        let texts = |doc: &Doc| -> Vec<String> {
            let blocks = doc.blocks_in_order().into_iter();
            let text = |b| Some(doc.paragraph(b)?.text.text.clone());
            blocks.filter_map(text).collect()
        };
        let by = Revision::new("Asha", "2026-12-22T10:00:00Z");
        let (older, old_link) = read();
        let mut e = ed_editor::rich::DocEditor::new(ed_text::FakeShaper, read().0);
        e.type_text("नयाँ start ");
        let newer = e.doc().clone();
        assert_ne!(texts(&older), texts(&newer));
        let (a, a_link) = compared(newer.clone(), read().1, read(), CompareWith::Older, &by);
        let new_file = (newer.clone(), read().1);
        let (b, b_link) = compared(older.clone(), old_link, new_file, CompareWith::Newer, &by);
        for (mut doc, link) in [(a, a_link), (b, b_link)] {
            assert!(!doc.changes().is_empty());
            let bytes = link.snapshot(&doc).encode().unwrap();
            let (back, _) = word_file::read_docx(&bytes).unwrap();
            assert_eq!(texts(&back), texts(&doc));
            assert_eq!(back.changes().len(), doc.changes().len());
            for op in doc.settle_all_changes(true) {
                ed_model::history::Document::apply(&mut doc, &op).unwrap();
            }
            assert_eq!(texts(&doc), texts(&newer));
        }
    }
}
