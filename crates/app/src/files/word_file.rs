//! A Word document's link to its .docx file: where it lives and the package
//! it was read from, which every save patches so that what the model does
//! not know stays as it was.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_docx::DocxFile;
use ed_editor::rich::DocEditor;
use ed_model::doc::Doc;
use ed_text::Shaper;

use super::disk::{Io, Stamp};
use super::instructions::Instructions;
use super::link::{Check, Link, SaveError};

pub struct WordFile {
    link: Link,
    /// The package the document was read from; `None` for a document made
    /// from nothing.
    base: Option<Arc<DocxFile>>,
    pub instructions: Instructions,
}

/// What is needed to encode the document away from the window.
pub struct Snapshot {
    pub doc: Doc,
    base: Option<Arc<DocxFile>>,
    pub instructions: Instructions,
}

impl Snapshot {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let r = match &self.base {
            Some(base) => base.save(&self.doc),
            None => ed_docx::save_new(&self.doc),
        };
        self.instructions.put(r.map_err(|e| e.to_string())?)
    }
}

/// Reads a .docx file. Errors are written for the user.
pub fn read_docx(bytes: &[u8]) -> Result<(Doc, WordFile), String> {
    let (doc, file) = ed_docx::open(bytes)
        .map_err(|e| format!("This is not a Word document that Nexis can read ({e})."))?;
    crate::fonts::of_document(&file);
    Ok((
        doc,
        WordFile {
            link: Link::default(),
            base: Some(Arc::new(file)),
            instructions: Instructions::read(bytes),
        },
    ))
}

/// The text of every paragraph in reading order, for checking a saved file.
fn paragraph_texts(doc: &Doc) -> Vec<String> {
    doc.blocks_in_order()
        .into_iter()
        .filter_map(|b| doc.paragraph(b).map(|p| p.text.text.clone()))
        .collect()
}

impl WordFile {
    /// A document made from nothing.
    pub fn new() -> WordFile {
        WordFile {
            link: Link::default(),
            base: None,
            instructions: Instructions::default(),
        }
    }

    /// For a document made from this one that has no file yet.
    pub fn derived(&self) -> WordFile {
        WordFile {
            link: Link::default(),
            base: self.base.clone(),
            instructions: self.instructions.clone(),
        }
    }

    /// A document read from `path`, whose bytes were `stamp` on disk.
    pub fn opened(mut self, path: PathBuf, stamp: Option<Stamp>) -> WordFile {
        self.link = Link::opened(path, stamp);
        self
    }

    pub fn path(&self) -> Option<&Path> {
        self.link.path()
    }

    pub fn stamp(&self) -> Option<Stamp> {
        self.link.stamp()
    }

    /// The file name, or `untitled` for a document never saved.
    pub fn name(&self, untitled: &str) -> String {
        self.link.name(untitled)
    }

    pub fn snapshot(&self, doc: &Doc) -> Snapshot {
        Snapshot {
            doc: doc.clone(),
            base: self.base.clone(),
            instructions: self.instructions.clone(),
        }
    }

    #[cfg(test)]
    pub fn unchanged_on_disk(&self) -> bool {
        self.link.unchanged_on_disk()
    }

    /// Saves the document to `path`, marks it saved and makes `path` its
    /// file. On error nothing changed, on disk or here, except as
    /// [`SaveError::Verify`] says.
    pub fn save<S: Shaper>(
        &mut self,
        editor: &mut DocEditor<S>,
        path: &Path,
        check: Check,
        io: &mut dyn Io,
    ) -> Result<(), SaveError> {
        let bytes = self
            .snapshot(editor.doc())
            .encode()
            .map_err(SaveError::Encode)?;
        self.link.write(&bytes, path, check, io)?;
        // Later saves still patch the package first read: what it holds
        // that the model does not know is in the original.
        let (back, _) = ed_docx::open(&bytes).map_err(|e| SaveError::Verify(e.to_string()))?;
        if paragraph_texts(&back) != paragraph_texts(editor.doc()) {
            return Err(SaveError::Verify("the text read back differs".into()));
        }
        editor.mark_saved();
        Ok(())
    }
}

impl Default for WordFile {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use ed_editor::Motion;
    use ed_editor::rich::{DocEditor, StyleChoice};
    use ed_model::doc::{Align, Block, BlockId, Inline, OBJECT, Pos};
    use ed_text::FakeShaper;

    use super::*;
    use crate::files::disk::{self, RealIo};
    use crate::files::link::Check;
    use crate::files::testdir::TestDir;

    const WORD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../docx/tests/data/word.docx");

    fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let package = ed_opc::Package::open(bytes).unwrap();
        package
            .part_names()
            .into_iter()
            .map(|n| (n.to_string(), package.part(n).unwrap().to_vec()))
            .collect()
    }

    fn open_path(path: &Path) -> (DocEditor<FakeShaper>, WordFile) {
        let (doc, link) = read_docx(&fs::read(path).unwrap()).unwrap();
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(800.0);
        e.display_list();
        (
            e,
            link.opened(path.to_path_buf(), disk::stamp(path).unwrap()),
        )
    }

    fn find(doc: &Doc, start: &str) -> BlockId {
        doc.blocks_in_order()
            .into_iter()
            .find(|b| {
                doc.paragraph(*b)
                    .is_some_and(|p| p.text.text.trim_start_matches(OBJECT).starts_with(start))
            })
            .unwrap_or_else(|| panic!("no paragraph starts with {start:?}"))
    }

    fn texts(doc: &Doc) -> Vec<String> {
        paragraph_texts(doc)
    }

    /// Opaque objects and blocks, by kind, in reading order.
    fn opaque(doc: &Doc) -> Vec<String> {
        let mut v = Vec::new();
        for b in doc.blocks_in_order() {
            match doc.block(b) {
                Some(Block::Paragraph(p)) => {
                    for o in &p.text.objects {
                        match o {
                            Inline::Opaque(o) => v.push(format!("{}:{}", o.kind, o.raw.len())),
                            Inline::Image(i) => v.push(format!("image:{}", i.media)),
                            Inline::Shape(s) => v.push(format!("shape:{}", s.form)),
                            Inline::Control(c) => v.push(format!("control:{}", c.text)),
                            Inline::Watermark(w) => v.push(format!("watermark:{}", w.text)),
                        }
                    }
                }
                Some(Block::Opaque(o)) => v.push(format!("block {}:{}", o.kind, o.raw.len())),
                _ => {}
            }
        }
        v
    }

    fn copy_of_word(dir: &TestDir) -> PathBuf {
        let path = dir.path().join("नेपाली report.docx");
        fs::copy(WORD, &path).unwrap();
        path
    }

    fn select(e: &mut DocEditor<FakeShaper>, block: BlockId, from: usize, to: usize) {
        e.select_range(Pos::new(block, from), Pos::new(block, to));
    }

    #[test]
    fn every_kind_of_edit_saves_and_reads_back_keeping_the_rest() {
        let dir = TestDir::new("word-edits");
        let path = copy_of_word(&dir);
        let before = parts(&fs::read(&path).unwrap());
        let (mut e, mut link) = open_path(&path);
        let original = e.doc().clone();
        let objects_before = opaque(&original);
        assert!(!objects_before.is_empty());

        // Typing at the start of a paragraph.
        let last = find(e.doc(), "last paragraph");
        e.select_range(Pos::new(last, 0), Pos::new(last, 0));
        e.type_text("Edited ");
        // Bold on a plain word.
        let plain = find(e.doc(), "Plain");
        select(&mut e, plain, 0, 5);
        e.toggle_bold();
        // Italic, a size and a colour on another.
        select(&mut e, plain, 30, 33);
        assert_eq!(e.selected_text(), "and");
        e.toggle_italic();
        e.set_size(16.0);
        e.set_color(Some(0xC00000));
        // Centred, and a style.
        let number_one = find(e.doc(), "number one");
        e.select_range(Pos::new(number_one, 0), Pos::new(number_one, 0));
        e.set_align(Align::Center);
        e.select_range(Pos::new(last, 0), Pos::new(last, 0));
        e.apply_style(StyleChoice::Heading2);
        // Typing next to an object keeps it.
        let note = find(e.doc(), "with a note");
        e.select_range(Pos::new(note, 0), Pos::new(note, 0));
        e.type_text("Now ");
        // A new paragraph, then joining two.
        let bullet_two = find(e.doc(), "bullet two");
        e.select_range(Pos::new(bullet_two, 6), Pos::new(bullet_two, 6));
        e.newline();
        e.type_text("split");
        let link_para = find(e.doc(), "a link");
        e.select_range(Pos::new(link_para, 6), Pos::new(link_para, 6));
        e.delete_forward();
        // Text in a table cell.
        let cell = find(e.doc(), "r1 c1");
        e.select_range(Pos::new(cell, 0), Pos::new(cell, 0));
        e.type_text("cell ");
        // Bullets on a paragraph that had none.
        let plain = find(e.doc(), "Plain");
        e.select_range(Pos::new(plain, 0), Pos::new(plain, 0));
        e.toggle_bullets();
        assert!(e.is_modified());
        let edited = e.doc().clone();

        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert!(!e.is_modified());
        // For checking with Word: `word_check.ps1 check` on this folder.
        if let Some(out) = std::env::var_os("NEXIS_WORD_SAMPLES") {
            fs::copy(&path, Path::new(&out).join("edited-by-nexis.docx")).unwrap();
        }
        let after = parts(&fs::read(&path).unwrap());
        // Every part the edits do not concern keeps its bytes.
        let may_change = [
            "/word/document.xml",
            "/word/styles.xml",
            "/word/numbering.xml",
        ];
        for (name, bytes) in &before {
            if !may_change.contains(&name.as_str()) {
                assert_eq!(Some(bytes), after.get(name), "{name} changed");
            }
        }
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        assert_ne!(before["/word/document.xml"], after["/word/document.xml"]);

        let (back, _) = open_path(&path);
        let doc = back.doc();
        assert_eq!(texts(doc), texts(&edited));
        assert_eq!(opaque(doc), objects_before, "objects lost or added");
        let t = texts(doc);
        assert!(t.contains(&"Edited last paragraph".to_string()));
        assert!(t.contains(&format!("Now with a note{OBJECT}")));
        // How the page number field itself is kept is the reader's business.
        assert!(t.iter().any(|t| t.starts_with("a linkPage ")));
        assert!(t.contains(&"bullet".to_string()));
        assert!(t.contains(&"split two".to_string()));
        assert!(t.iter().any(|x| x.starts_with("cell r1 c1")));
        let plain = find(doc, "Plain");
        assert!(doc.char_format(Pos::new(plain, 0)).unwrap().bold);
        let n = doc.char_format(Pos::new(plain, 31)).unwrap();
        assert!(n.italic);
        assert_eq!(n.size, 32);
        assert_eq!(n.color, Some(0xC00000));
        assert!(doc.list_label(plain).is_some());
        let last = find(doc, "Edited last");
        assert_eq!(
            doc.para_format(last).unwrap().style.as_deref(),
            Some("Heading2")
        );
        let number_one = find(doc, "number one");
        assert_eq!(
            doc.para_format(number_one).unwrap().align,
            Some(Align::Center)
        );
        // Paragraphs no edit touched kept their formatting.
        let heading = find(doc, "Word file");
        assert_eq!(
            doc.para_format(heading),
            original.para_format(find(&original, "Word file"))
        );
    }

    #[test]
    fn undo_after_saving_returns_to_the_file_as_it_was() {
        let dir = TestDir::new("word-undo");
        let path = copy_of_word(&dir);
        let original_bytes = fs::read(&path).unwrap();
        let (mut e, mut link) = open_path(&path);
        let original = e.doc().clone();
        e.move_cursor(Motion::DocEnd, false);
        e.type_text("more");
        e.newline();
        e.type_text("and more");
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        while e.undo() {}
        assert!(e.is_modified());
        assert_eq!(*e.doc(), original);
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        // The body is written again, so compare what it holds.
        let (back, _) = open_path(&path);
        assert_eq!(texts(back.doc()), texts(&original));
        let before = parts(&original_bytes);
        let after = parts(&fs::read(&path).unwrap());
        for (name, bytes) in &before {
            if name != "/word/document.xml" {
                assert_eq!(Some(bytes), after.get(name), "{name}");
            }
        }
    }

    #[test]
    fn a_new_document_is_saved_from_nothing_and_again() {
        let dir = TestDir::new("word-new");
        let path = dir.path().join("नयाँ.docx");
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        let mut link = WordFile::new();
        assert_eq!(link.name("Document1"), "Document1");
        e.type_text("नमस्ते world");
        e.newline();
        e.apply_style(StyleChoice::Heading1);
        e.type_text("Heading");
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert_eq!(link.name("Document1"), "नयाँ.docx");
        e.newline();
        e.type_text("third");
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        let (back, _) = open_path(&path);
        assert_eq!(texts(back.doc()), ["नमस्ते world", "Heading", "third"]);
        let h = find(back.doc(), "Heading");
        assert_eq!(
            back.doc().para_format(h).unwrap().style.as_deref(),
            Some("Heading1")
        );
    }

    #[test]
    fn a_file_changed_on_disk_is_not_overwritten_unless_asked() {
        let dir = TestDir::new("word-changed");
        let path = copy_of_word(&dir);
        let (mut e, mut link) = open_path(&path);
        e.type_text("mine ");
        let theirs = b"not really a document";
        fs::write(&path, theirs).unwrap();
        assert!(!link.unchanged_on_disk());
        assert_eq!(
            link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo),
            Err(SaveError::Changed)
        );
        assert_eq!(fs::read(&path).unwrap(), theirs);
        assert!(e.is_modified());
        link.save(&mut e, &path, Check::Overwrite, &mut RealIo)
            .unwrap();
        let (back, _) = open_path(&path);
        assert!(texts(back.doc())[0].starts_with("mine "));
    }

    #[test]
    fn save_as_moves_the_link_and_leaves_the_original() {
        let dir = TestDir::new("word-save-as");
        let path = copy_of_word(&dir);
        let original = fs::read(&path).unwrap();
        let (mut e, mut link) = open_path(&path);
        e.type_text("copy ");
        let other = dir.path().join("other.docx");
        link.save(&mut e, &other, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert_eq!(link.path(), Some(other.as_path()));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(parts(&fs::read(&other).unwrap()).contains_key("/word/comments.xml"));
    }

    #[test]
    fn a_recovery_copy_reads_back_as_a_document() {
        let dir = TestDir::new("word-recovery");
        let path = copy_of_word(&dir);
        let (mut e, link) = open_path(&path);
        e.type_text("unsaved ");
        let bytes = link.snapshot(e.doc()).encode().unwrap();
        let (doc, _) = read_docx(&bytes).unwrap();
        assert_eq!(texts(&doc), texts(e.doc()));
        assert_eq!(opaque(&doc), opaque(e.doc()));
    }

    /// With `NEXIS_WORD_SAMPLES` set, writes files to look at and to check
    /// with Word: `word.docx` with its picture and table moved to the top.
    #[test]
    fn samples_for_checking() {
        let Some(out) = std::env::var_os("NEXIS_WORD_SAMPLES") else {
            return;
        };
        let dir = TestDir::new("word-samples");
        let path = copy_of_word(&dir);
        let (mut e, mut link) = open_path(&path);
        let pic = find(e.doc(), "picture");
        let table = e
            .doc()
            .body()
            .iter()
            .copied()
            .find(|b| e.doc().table(*b).is_some())
            .unwrap();
        let ops = vec![
            ed_model::doc_ops::DocOp::MoveBlocks {
                first: table,
                count: 1,
                parent: ed_model::doc::Container::Body,
                after: None,
            },
            ed_model::doc_ops::DocOp::MoveBlocks {
                first: pic,
                count: 1,
                parent: ed_model::doc::Container::Body,
                after: None,
            },
        ];
        e.apply_ops("Move", ops).unwrap();
        let target = Path::new(&out).join("picture-first.docx");
        link.save(&mut e, &target, Check::Overwrite, &mut RealIo)
            .unwrap();
    }

    #[test]
    fn unreadable_files_are_refused_with_a_message() {
        let e = read_docx(b"PK\x03\x04 not a zip").err().unwrap();
        assert!(e.starts_with("This is not a Word document"), "{e}");
        assert!(read_docx(&[]).is_err());
        // A workbook is not a document.
        let xlsx = fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../xlsx/tests/data/excel.xlsx"
        ))
        .unwrap();
        assert!(read_docx(&xlsx).is_err());
    }
}
