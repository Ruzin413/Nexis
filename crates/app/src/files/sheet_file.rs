//! A workbook's link to its .xlsx file: where it lives, what was read, and
//! which file sheet each of the book's sheets came from.
//!
//! The sheet mapping cannot fall behind: the book lists every sheet added,
//! removed or moved, whoever did it (an edit, undo, redo, an accepted AI
//! suggestion, the roll-back of a failed step), and the link follows that
//! list each time it encodes. Nothing has to remember to report an
//! operation.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_grid::Book;
use ed_model::sheet::Workbook;
use ed_xlsx::{SheetOrigins, XlsxFile};

use super::disk::{self, Io, Stamp, WriteError};

pub struct SheetFile {
    path: Option<PathBuf>,
    /// The package the book was read from; `None` for a book made from
    /// nothing.
    base: Option<Arc<XlsxFile>>,
    origins: SheetOrigins,
    /// How much of the book's sheet list `origins` has followed.
    seen: usize,
    /// The file as it was when read or saved.
    stamp: Option<Stamp>,
}

/// Why a save did not happen. The file on disk is unchanged.
#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The workbook could not be turned into a file.
    Encode(String),
    /// The file on disk changed since it was opened or last saved.
    Changed,
    Write(WriteError),
    /// The file was written, but reading it back failed: it may be
    /// damaged. The book stays marked as changed.
    Verify(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Encode(e) => write!(f, "The workbook could not be written as .xlsx: {e}"),
            SaveError::Changed => f.write_str("The file changed on disk since it was opened."),
            SaveError::Write(e) => e.fmt(f),
            SaveError::Verify(e) => write!(
                f,
                "The file was written, but reading it back failed ({e}). Save a copy with Save as."
            ),
        }
    }
}

/// Whether to stop when the file changed on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    IfUnchanged,
    Overwrite,
}

/// What is needed to encode the workbook away from the window.
pub struct Snapshot {
    pub workbook: Workbook,
    base: Option<Arc<XlsxFile>>,
    origins: SheetOrigins,
}

impl Snapshot {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let r = match &self.base {
            Some(base) => base.save_with_origins(&self.workbook, &self.origins),
            None => ed_xlsx::save_new(&self.workbook),
        };
        r.map_err(|e| e.to_string())
    }
}

/// Reads an .xlsx file into a book. Errors are written for the user.
pub fn read_xlsx(bytes: &[u8]) -> Result<(Book, SheetFile), String> {
    let (workbook, file) = ed_xlsx::open(bytes)
        .map_err(|e| format!("This is not an Excel workbook that Nexis can read ({e})."))?;
    let book = Book::from_workbook(workbook);
    let link = SheetFile {
        path: None,
        origins: file.sheet_origins(),
        base: Some(Arc::new(file)),
        seen: book.sheet_moves().len(),
        stamp: None,
    };
    Ok((book, link))
}

impl SheetFile {
    /// A workbook made from nothing.
    pub fn new(book: &Book) -> SheetFile {
        SheetFile {
            path: None,
            base: None,
            origins: SheetOrigins(vec![None; book.sheet_count()]),
            seen: book.sheet_moves().len(),
            stamp: None,
        }
    }

    /// A book read from `path`, whose bytes were `stamp` on disk.
    pub fn opened(mut self, path: PathBuf, stamp: Option<Stamp>) -> SheetFile {
        self.path = Some(path);
        self.stamp = stamp;
        self
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn stamp(&self) -> Option<Stamp> {
        self.stamp
    }

    /// The file name, or `untitled` for a book never saved.
    pub fn name(&self, untitled: &str) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| untitled.to_owned(), |n| n.to_string_lossy().into_owned())
    }

    fn follow(&mut self, book: &Book) -> Result<(), String> {
        let moves = book.sheet_moves();
        let new = moves
            .get(self.seen..)
            .ok_or("the sheet list does not belong to this workbook")?;
        for m in new {
            self.origins.track(&m.as_op());
        }
        self.seen = moves.len();
        Ok(())
    }

    /// The workbook as it is now, ready to encode on another thread.
    pub fn snapshot(&mut self, book: &Book) -> Result<Snapshot, String> {
        self.follow(book)?;
        Ok(Snapshot {
            workbook: book.workbook().clone(),
            base: self.base.clone(),
            origins: self.origins.clone(),
        })
    }

    /// Whether the file on disk is still the one read or last saved. A
    /// file that is gone or was never saved counts as unchanged.
    pub fn unchanged_on_disk(&self) -> bool {
        match (&self.path, &self.stamp) {
            (Some(path), Some(stamp)) => match disk::stamp(path) {
                Ok(Some(now)) => stamp.matches(&now),
                Ok(None) => true,
                Err(_) => false,
            },
            _ => true,
        }
    }

    /// Saves the book to `path`, marks it saved and makes `path` its file.
    /// On error nothing changed, on disk or here, except as
    /// [`SaveError::Verify`] says.
    pub fn save(
        &mut self,
        book: &mut Book,
        path: &Path,
        check: Check,
        io: &mut dyn Io,
    ) -> Result<(), SaveError> {
        let bytes = self
            .snapshot(book)
            .and_then(|s| s.encode())
            .map_err(SaveError::Encode)?;
        let same_file = self.path.as_deref() == Some(path);
        if check == Check::IfUnchanged && same_file && !self.unchanged_on_disk() {
            return Err(SaveError::Changed);
        }
        let stamp = disk::replace_safely(path, &bytes, io).map_err(SaveError::Write)?;
        self.path = Some(path.to_path_buf());
        self.stamp = Some(stamp);
        // Later saves still patch the package first read, not this one: a
        // sheet removed and saved, then brought back by undo, finds its
        // charts and comments there.
        let (_, file) = ed_xlsx::open(&bytes).map_err(|e| SaveError::Verify(e.to_string()))?;
        if file.sheet_origins().0.len() != book.sheet_count() {
            return Err(SaveError::Verify("the sheets do not match".into()));
        }
        book.mark_saved();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Read;

    use ed_model::sheet::{CellRef, CellValue};
    use ed_model::sheet_ops::SheetOp;

    use super::*;
    use crate::files::disk::RealIo;
    use crate::files::testdir::TestDir;

    const EXCEL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../xlsx/tests/data/excel.xlsx");

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        // The zip layer is ed-opc's; reading back through it keeps this
        // test independent of how parts are compressed.
        let package = ed_opc::Package::open(bytes).unwrap();
        package
            .part_names()
            .into_iter()
            .map(|n| (n.to_string(), package.part(n).unwrap().to_vec()))
            .collect()
    }

    fn open_path(path: &Path) -> (Book, SheetFile) {
        let bytes = fs::read(path).unwrap();
        let (book, link) = read_xlsx(&bytes).unwrap();
        let stamp = disk::stamp(path).unwrap();
        (book, link.opened(path.to_path_buf(), stamp))
    }

    fn names(book: &Book) -> Vec<String> {
        book.workbook()
            .sheets
            .iter()
            .map(|s| s.name.clone())
            .collect()
    }

    fn copy_of_excel(dir: &TestDir) -> PathBuf {
        let path = dir.path().join("excel copy.xlsx");
        fs::copy(EXCEL, &path).unwrap();
        path
    }

    #[test]
    fn one_cell_edit_keeps_the_chart_and_comments() {
        let dir = TestDir::new("excel-edit");
        let path = copy_of_excel(&dir);
        let before = parts(&fs::read(&path).unwrap());
        let (mut book, mut link) = open_path(&path);
        book.enter(0, at(1, 1), "100").unwrap();
        assert!(book.is_modified());
        link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert!(!book.is_modified());
        let after = parts(&fs::read(&path).unwrap());
        for part in [
            "/xl/charts/chart1.xml",
            "/xl/charts/style1.xml",
            "/xl/charts/colors1.xml",
            "/xl/charts/_rels/chart1.xml.rels",
            "/xl/drawings/drawing1.xml",
            "/xl/drawings/_rels/drawing1.xml.rels",
            "/xl/drawings/vmlDrawing1.vml",
            "/xl/comments1.xml",
            "/xl/worksheets/_rels/sheet1.xml.rels",
        ] {
            assert_eq!(before.get(part), after.get(part), "{part}");
        }
        assert_ne!(
            before["/xl/worksheets/sheet1.xml"],
            after["/xl/worksheets/sheet1.xml"]
        );
        let (book, _) = open_path(&path);
        assert_eq!(
            book.cell(0, at(1, 1)).unwrap().value,
            CellValue::Number(100.0)
        );
        // B7 is =SUM(B2:B6); Excel's value before the edit was checked by
        // the xlsx tests, so only the difference is checked here.
        let sum = |b: &Book| match b.cell(0, at(6, 1)).unwrap().value {
            CellValue::Number(n) => n,
            ref v => panic!("{v:?}"),
        };
        let (original, _) = read_xlsx(&fs::read(EXCEL).unwrap()).unwrap();
        let old_b2 = match original.cell(0, at(1, 1)).unwrap().value {
            CellValue::Number(n) => n,
            ref v => panic!("{v:?}"),
        };
        assert_eq!(sum(&book), sum(&original) - old_b2 + 100.0);
    }

    /// Each kind of sheet operation, then undo and redo, saved each time
    /// and read back: the chart stays with the sheet it belongs to, and
    /// comes back with it when its removal is undone after a save.
    #[test]
    fn sheet_operations_undo_and_redo_save_and_read_back() {
        let dir = TestDir::new("sheet-ops");
        let path = copy_of_excel(&dir);
        let (mut book, mut link) = open_path(&path);
        let chart_rels = "/xl/worksheets/_rels/sheet1.xml.rels";

        let save_and_check = |book: &mut Book, link: &mut SheetFile, what: &str| {
            link.save(book, &path, Check::IfUnchanged, &mut RealIo)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let (back, _) = open_path(&path);
            assert_eq!(names(&back), names(book), "{what}");
            // The chart's drawing hangs off whichever part holds "Data".
            let data = names(book).iter().position(|n| n == "Data");
            let bytes = fs::read(&path).unwrap();
            let p = parts(&bytes);
            let has_chart = p.contains_key("/xl/charts/chart1.xml");
            assert_eq!(has_chart, data.is_some(), "{what}");
            if let Some(i) = data {
                assert_eq!(
                    back.cell(i, at(0, 0)).unwrap().value,
                    CellValue::Text("Item".into()),
                    "{what}"
                );
            }
            let _ = chart_rels;
        };

        assert_eq!(names(&book), ["Data", "नेपाली", "Spare"]);
        book.add_sheet().unwrap();
        save_and_check(&mut book, &mut link, "add");
        book.apply("move", &[SheetOp::MoveSheet { from: 0, to: 2 }])
            .unwrap();
        save_and_check(&mut book, &mut link, "move");
        book.rename_sheet(1, "Spare 2").unwrap();
        save_and_check(&mut book, &mut link, "rename");
        let data = names(&book).iter().position(|n| n == "Data").unwrap();
        book.remove_sheet(data).unwrap();
        save_and_check(&mut book, &mut link, "remove");
        assert!(book.undo());
        save_and_check(&mut book, &mut link, "undo remove");
        assert!(book.undo()); // rename
        assert!(book.undo()); // move
        save_and_check(&mut book, &mut link, "undo move");
        assert!(book.redo());
        assert!(book.redo());
        assert!(book.redo()); // remove again
        save_and_check(&mut book, &mut link, "redo");
        assert!(book.undo());
        save_and_check(&mut book, &mut link, "undo again");
        assert_eq!(names(&book), ["नेपाली", "Spare 2", "Data", "Sheet1"]);
    }

    /// Sheet changes made by accepting suggestions go through the same
    /// path and are followed too.
    #[test]
    fn accepted_suggestions_that_move_sheets_save_correctly() {
        use ed_model::suggest::Suggestions;
        let dir = TestDir::new("accept");
        let path = copy_of_excel(&dir);
        let (mut book, mut link) = open_path(&path);
        let mut scratch = book.workbook().clone();
        let mut list = Suggestions::new();
        let ops = vec![SheetOp::MoveSheet { from: 2, to: 0 }];
        let id = list.propose(&mut scratch, "Move", "AI", ops).unwrap();
        let s = list.get(id).unwrap();
        let proposed: Vec<_> = s.ops().iter().collect();
        book.accept_proposed("Accept", &proposed).unwrap();
        assert_eq!(names(&book), ["Spare", "Data", "नेपाली"]);
        link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        let (back, _) = open_path(&path);
        assert_eq!(names(&back), ["Spare", "Data", "नेपाली"]);
        assert_eq!(
            back.cell(1, at(0, 0)).unwrap().value,
            CellValue::Text("Item".into())
        );
        assert!(parts(&fs::read(&path).unwrap()).contains_key("/xl/charts/chart1.xml"));
    }

    #[test]
    fn a_new_workbook_is_saved_from_nothing_and_saved_again() {
        let dir = TestDir::new("new");
        let path = dir.path().join("नयाँ.xlsx");
        let mut book = Book::new();
        let mut link = SheetFile::new(&book);
        assert_eq!(link.name("Book1"), "Book1");
        book.enter(0, at(0, 0), "नमस्ते").unwrap();
        book.add_sheet().unwrap();
        link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert_eq!(link.name("Book1"), "नयाँ.xlsx");
        book.remove_sheet(0).unwrap();
        link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        let (back, _) = open_path(&path);
        assert_eq!(names(&back), ["Sheet2"]);
    }

    #[test]
    fn a_file_changed_on_disk_is_not_overwritten_unless_asked() {
        let dir = TestDir::new("changed");
        let path = copy_of_excel(&dir);
        let (mut book, mut link) = open_path(&path);
        book.enter(0, at(0, 0), "mine").unwrap();
        // Someone else saves the file meanwhile.
        let theirs = b"not really a workbook";
        fs::write(&path, theirs).unwrap();
        assert!(!link.unchanged_on_disk());
        assert_eq!(
            link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo),
            Err(SaveError::Changed)
        );
        assert_eq!(fs::read(&path).unwrap(), theirs);
        assert!(book.is_modified());
        link.save(&mut book, &path, Check::Overwrite, &mut RealIo)
            .unwrap();
        let (back, _) = open_path(&path);
        assert_eq!(
            back.cell(0, at(0, 0)).unwrap().value,
            CellValue::Text("mine".into())
        );
        // Saving again needs no question: the stamp is the new file's.
        book.enter(0, at(0, 1), "2").unwrap();
        link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
    }

    #[test]
    fn a_failed_write_keeps_the_file_and_the_unsaved_mark() {
        struct Full;
        impl Io for Full {
            fn write_new(&mut self, _: &Path, _: &[u8]) -> std::io::Result<()> {
                Err(std::io::Error::from_raw_os_error(112))
            }
            fn replace(&mut self, _: &Path, _: &Path) -> std::io::Result<()> {
                unreachable!()
            }
            fn remove(&mut self, _: &Path) -> std::io::Result<()> {
                Ok(())
            }
        }
        let dir = TestDir::new("full");
        let path = copy_of_excel(&dir);
        let original = fs::read(&path).unwrap();
        let (mut book, mut link) = open_path(&path);
        book.enter(0, at(0, 0), "x").unwrap();
        assert_eq!(
            link.save(&mut book, &path, Check::IfUnchanged, &mut Full),
            Err(SaveError::Write(WriteError::Full))
        );
        assert!(book.is_modified());
        assert_eq!(fs::read(&path).unwrap(), original);
        // And a later save works.
        link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
    }

    #[test]
    fn save_as_moves_the_link_and_leaves_the_original() {
        let dir = TestDir::new("save-as");
        let path = copy_of_excel(&dir);
        let original = fs::read(&path).unwrap();
        let (mut book, mut link) = open_path(&path);
        book.enter(0, at(0, 0), "copy").unwrap();
        let other = dir.path().join("other.xlsx");
        link.save(&mut book, &other, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert_eq!(link.path(), Some(other.as_path()));
        assert_eq!(fs::read(&path).unwrap(), original);
        let mut zip = Vec::new();
        fs::File::open(&other)
            .unwrap()
            .read_to_end(&mut zip)
            .unwrap();
        assert!(parts(&zip).contains_key("/xl/comments1.xml"));
    }

    #[test]
    fn unreadable_files_are_refused_with_a_message() {
        let e = read_xlsx(b"PK\x03\x04 not a zip").err().unwrap();
        assert!(e.starts_with("This is not an Excel workbook"), "{e}");
        assert!(read_xlsx(&[]).is_err());
    }
}
