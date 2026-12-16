//! Saving and recovery together with the rest of the app's logic.

use std::fs;
use std::path::{Path, PathBuf};

use ed_grid::Book;
use ed_model::sheet::{Cell, CellRef, CellValue, Workbook};
use ed_model::sheet_ops::SheetOp;
use ed_model::suggest::Suggestions;
use ed_store::Store;
use ed_ui::chat::CardState;

use super::disk::{self, RealIo, Stamp};
use super::recovery::{self, Session};
use super::sheet_file::{Check, SaveError, SheetFile, read_xlsx};
use super::testdir::TestDir;
use crate::ai::review::Review;

const EXCEL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../xlsx/tests/data/excel.xlsx");

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn open(path: &Path) -> (Book, SheetFile) {
    let (book, link) = read_xlsx(&fs::read(path).unwrap()).unwrap();
    (
        book,
        link.opened(path.to_path_buf(), disk::stamp(path).unwrap()),
    )
}

fn value(book: &Book, row: u32, col: u32) -> Option<CellValue> {
    book.cell(0, at(row, col)).map(|c| c.value.clone())
}

#[test]
fn a_pending_suggestion_is_not_saved_and_stays_pending() {
    let dir = TestDir::new("pending");
    let path = dir.path().join("Budget.xlsx");
    fs::copy(EXCEL, &path).unwrap();
    let (mut book, mut link) = open(&path);
    let mut review = Review::default();
    let snapshot: Workbook = book.workbook().clone();
    let mut scratch = snapshot.clone();
    let mut list = Suggestions::new();
    let batch = review.open_batch(snapshot, book.structure_version());
    let op = SheetOp::set_cell(
        0,
        at(20, 0),
        Cell {
            value: CellValue::Text("from the AI".into()),
            ..Cell::default()
        },
    );
    let id = list
        .propose(&mut scratch, "Set A21", "AI", vec![op])
        .unwrap();
    let card = review.add(batch, id, "Set A21");
    review.fill(batch, list, &book);
    assert_eq!(review.card(card).unwrap().state, CardState::Pending);

    book.enter(0, at(1, 1), "100").unwrap();
    link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
        .unwrap();
    review.check(&book);

    let (back, _) = open(&path);
    assert_eq!(value(&back, 20, 0), None);
    assert_eq!(value(&back, 1, 1), Some(CellValue::Number(100.0)));
    assert_eq!(review.card(card).unwrap().state, CardState::Pending);
    assert_eq!(review.pending_cells(&book).len(), 1);
    // Accepting it later is an ordinary change, saved by the next save.
    review.accept(card, &mut book).unwrap();
    assert!(book.is_modified());
    link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
        .unwrap();
    let (back, _) = open(&path);
    assert_eq!(
        value(&back, 20, 0),
        Some(CellValue::Text("from the AI".into()))
    );
}

/// Work autosaved by a session that then crashed is found by the next
/// session, opens as unsaved work that knows its file, and saves there,
/// unless the file changed after the copy was taken.
#[test]
fn crashed_work_is_recovered_into_its_original_file() {
    let dir = TestDir::new("recover");
    let sessions = dir.path().join("sessions");
    let path = dir.path().join("खर्च.xlsx");
    fs::copy(EXCEL, &path).unwrap();
    let mut store = Store::open(dir.path().join("nexis.db")).unwrap();

    // The first session edits and autosaves, then dies.
    let crashed = Session::start(Some(&sessions), 1);
    let (mut book, mut link) = open(&path);
    book.enter(0, at(1, 1), "250").unwrap();
    book.add_sheet().unwrap();
    let modified = link.stamp().and_then(|s| s.modified_ms);
    let bytes = link.snapshot(&book).unwrap().encode().unwrap();
    store
        .save_recovery(&crashed.doc_id(link.path()), &bytes, 1_000, modified)
        .unwrap();
    drop(crashed);

    // The next session finds it.
    let me = Session::start(Some(&sessions), 2);
    let left = recovery::left_behind(&store, &me);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].path.as_deref(), Some(path.as_path()));
    let copy = store.load_recovery(&left[0].doc).unwrap().unwrap();
    let restore = || {
        let (mut book, link) = read_xlsx(&copy.bytes).unwrap();
        let stamp = copy.file_modified_at.map(|m| Stamp {
            modified_ms: Some(m),
            len: None,
        });
        book.mark_unsaved();
        (book, link.opened(path.clone(), stamp))
    };
    let (mut book, mut link) = restore();
    assert!(book.is_modified());
    assert_eq!(link.name("Book1"), "खर्च.xlsx");
    assert_eq!(value(&book, 1, 1), Some(CellValue::Number(250.0)));
    assert_eq!(book.sheet_count(), 4);
    link.save(&mut book, &path, Check::IfUnchanged, &mut RealIo)
        .unwrap();
    let (back, _) = open(&path);
    assert_eq!(value(&back, 1, 1), Some(CellValue::Number(250.0)));
    assert_eq!(back.sheet_count(), 4);
    store.delete_recovery(&left[0].doc).unwrap();
    assert!(recovery::left_behind(&store, &me).is_empty());

    // Had someone changed the file after the copy was taken, saving asks.
    let (mut book, mut link) = restore();
    let stale = PathBuf::from(&path);
    assert_eq!(
        link.save(&mut book, &stale, Check::IfUnchanged, &mut RealIo),
        Err(SaveError::Changed)
    );
}
