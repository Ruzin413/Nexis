//! Recovery copies of unsaved work, written to the store in the background,
//! and finding the copies a crashed session left behind.
//!
//! Several Nexis windows may run at once and share one store, so each copy
//! is labelled with the session that wrote it, and each session holds a
//! lock file while it runs. A copy whose session's lock can be taken was
//! left by a session that ended without cleaning up: a crash.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use ed_store::{DocId, Store};

use super::disk;
use ed_ui::Kind;

use super::{sheet_file, slides_file, word_file};

/// A document as it is now, to encode on another thread.
pub enum Snapshot {
    Sheet(Box<sheet_file::Snapshot>),
    Word(Box<word_file::Snapshot>),
    Slides(Box<slides_file::Snapshot>),
}

impl Snapshot {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        match self {
            Snapshot::Sheet(s) => s.encode(),
            Snapshot::Word(w) => w.encode(),
            Snapshot::Slides(s) => s.encode(),
        }
    }
}

impl From<sheet_file::Snapshot> for Snapshot {
    fn from(s: sheet_file::Snapshot) -> Self {
        Snapshot::Sheet(Box::new(s))
    }
}

impl From<word_file::Snapshot> for Snapshot {
    fn from(w: word_file::Snapshot) -> Self {
        Snapshot::Word(Box::new(w))
    }
}

impl From<slides_file::Snapshot> for Snapshot {
    fn from(s: slides_file::Snapshot) -> Self {
        Snapshot::Slides(Box::new(s))
    }
}

/// Copy this long after changes stop...
pub const QUIET_MS: i64 = 3_000;
/// ...and at least this often while they go on.
pub const MAX_MS: i64 = 60_000;

/// When a recovery copy is due.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timer {
    first_change: Option<i64>,
    last_change: Option<i64>,
}

impl Timer {
    /// The book changed at `now` (Unix ms).
    pub fn changed(&mut self, now: i64) {
        self.first_change.get_or_insert(now);
        self.last_change = Some(now);
    }

    /// `every_secs` is how often the user wants copies; 0 is a moment after
    /// changes stop.
    pub fn due(&self, now: i64, every_secs: u32) -> bool {
        match (self.first_change, self.last_change) {
            (Some(first), _) if every_secs > 0 => now - first >= i64::from(every_secs) * 1000,
            (Some(first), Some(last)) => now - last >= QUIET_MS || now - first >= MAX_MS,
            _ => false,
        }
    }

    /// A copy was taken, or the changes were saved or dropped.
    pub fn reset(&mut self) {
        *self = Timer::default();
    }
}

/// This run of the app, while it lasts.
pub struct Session {
    pub id: String,
    /// Where sessions keep their lock files; `None` when the store lives
    /// only in memory.
    dir: Option<PathBuf>,
    lock: Option<File>,
}

impl Session {
    /// Starts a session with a lock file in `dir`, and removes the lock
    /// files of sessions that ended.
    pub fn start(dir: Option<&Path>, now: i64) -> Session {
        let id = format!("{now}-{}", std::process::id());
        if let Some(dir) = dir {
            sweep(dir);
        }
        let lock = dir.and_then(|d| {
            std::fs::create_dir_all(d).ok()?;
            disk::try_lock(&d.join(format!("{id}.lock"))).ok().flatten()
        });
        Session {
            id,
            dir: dir.map(Path::to_path_buf),
            lock,
        }
    }

    /// Ends the session normally: its lock file goes.
    pub fn end(&mut self) {
        if let (Some(file), Some(dir)) = (self.lock.take(), &self.dir) {
            drop(file);
            let _ = std::fs::remove_file(dir.join(format!("{}.lock", self.id)));
        }
    }

    /// The store's id for this session's copy of a workbook saved at
    /// `path`, or of an unsaved one.
    pub fn doc_id(&self, path: Option<&Path>) -> DocId {
        let path = path.map(|p| p.to_string_lossy().into_owned());
        DocId::unsaved(format!("{}|{}", self.id, path.unwrap_or_default()))
    }

    /// The same for a Word document. `*`, which no file name holds, marks
    /// it as one.
    pub fn word_doc_id(&self, path: Option<&Path>) -> DocId {
        let path = path.map(|p| p.to_string_lossy().into_owned());
        DocId::unsaved(format!(
            "{}|{WORD_MARK}{}",
            self.id,
            path.unwrap_or_default()
        ))
    }

    /// The same for a presentation.
    pub fn slides_doc_id(&self, path: Option<&Path>) -> DocId {
        let path = path.map(|p| p.to_string_lossy().into_owned());
        DocId::unsaved(format!(
            "{}|{SLIDES_MARK}{}",
            self.id,
            path.unwrap_or_default()
        ))
    }

    /// The id of this session's copy of a document of `kind`.
    pub fn id_for(&self, kind: Kind, path: Option<&Path>) -> DocId {
        match kind {
            Kind::Excel => self.doc_id(path),
            Kind::Word => self.word_doc_id(path),
            Kind::Presentation => self.slides_doc_id(path),
            // Only read, so never copied.
            Kind::Pdf => self.doc_id(path),
        }
    }

    /// Whether the session that wrote a copy has ended. This session and
    /// sessions holding their lock are alive.
    fn ended(&self, session: &str) -> bool {
        if session == self.id {
            return false;
        }
        let Some(dir) = &self.dir else {
            return true;
        };
        let lock = dir.join(format!("{session}.lock"));
        if !lock.exists() || session.is_empty() || session.contains(['/', '\\', '.']) {
            return true;
        }
        match disk::try_lock(&lock) {
            Ok(Some(file)) => {
                drop(file);
                let _ = std::fs::remove_file(&lock);
                true
            }
            Ok(None) => false,
            Err(_) => false,
        }
    }
}

/// Removes lock files nobody holds. A file younger than a minute is left
/// alone: its session may be about to take it.
fn sweep(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let young = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_none_or(|age| age.as_secs() < 60);
        if young || path.extension().is_none_or(|e| e != "lock") {
            continue;
        }
        if let Ok(Some(file)) = disk::try_lock(&path) {
            drop(file);
            let _ = std::fs::remove_file(&path);
        }
    }
}

const WORD_MARK: &str = "*docx|";
const SLIDES_MARK: &str = "*pptx|";

/// A copy left by an ended session, as the start page offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub doc: DocId,
    /// A workbook, a Word document or a presentation.
    pub kind: Kind,
    /// The file the work belongs to, if it had been saved.
    pub path: Option<PathBuf>,
    pub saved_at: i64,
    pub file_modified_at: Option<i64>,
}

/// Reads a copy's label back into its session, path and kind.
fn parse(doc: &DocId) -> (String, Option<PathBuf>, Kind) {
    match doc {
        DocId::Path(p) => (String::new(), Some(PathBuf::from(p)), Kind::Excel),
        DocId::Unsaved(label) => match label.split_once('|') {
            Some((session, rest)) => {
                let (path, kind) = if let Some(path) = rest.strip_prefix(WORD_MARK) {
                    (path, Kind::Word)
                } else if let Some(path) = rest.strip_prefix(SLIDES_MARK) {
                    (path, Kind::Presentation)
                } else {
                    (rest, Kind::Excel)
                };
                (
                    session.to_owned(),
                    (!path.is_empty()).then(|| PathBuf::from(path)),
                    kind,
                )
            }
            None => (String::new(), None, Kind::Excel),
        },
    }
}

/// Copies whose sessions ended, newest first.
pub fn left_behind(store: &Store, session: &Session) -> Vec<Left> {
    let Ok(entries) = store.list_recoveries() else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|e| {
            let (owner, path, kind) = parse(&e.doc);
            session.ended(&owner).then_some(Left {
                doc: e.doc,
                kind,
                path,
                saved_at: e.saved_at,
                file_modified_at: e.file_modified_at,
            })
        })
        .collect()
}

pub enum Job {
    Save {
        doc: DocId,
        snapshot: Snapshot,
        /// The original file's modification time when it was read.
        file_modified_at: Option<i64>,
        at: i64,
    },
    Delete(DocId),
    /// Answers once every earlier job is done.
    /// What a file held before it was saved over.
    Version {
        path: String,
        bytes: Vec<u8>,
        at: i64,
    },
    Flush(Sender<()>),
}

/// Writes recovery copies on its own thread, in the order asked, so a
/// deletion after a save is never overtaken by an older copy.
pub struct Autosaver {
    jobs: Sender<Job>,
    /// Problems to show, such as a full disk.
    pub problems: Receiver<String>,
}

impl Autosaver {
    pub fn start(store: Arc<Mutex<Store>>) -> Autosaver {
        let (jobs, rx) = mpsc::channel::<Job>();
        let (problem_tx, problems) = mpsc::channel();
        thread::Builder::new()
            .name("autosave".into())
            .spawn(move || {
                for job in rx {
                    if let Err(e) = run(&store, job) {
                        let _ = problem_tx.send(e);
                    }
                }
            })
            .expect("start the autosave thread");
        Autosaver { jobs, problems }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Waits until every job sent so far is done, as when the window
    /// closes: a copy being written must not outlive a decision to drop it.
    pub fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        self.send(Job::Flush(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
    }
}

fn run(store: &Mutex<Store>, job: Job) -> Result<(), String> {
    match job {
        Job::Save {
            doc,
            snapshot,
            file_modified_at,
            at,
        } => {
            let bytes = snapshot.encode()?;
            let mut store = store.lock().map_err(|_| "the store is unusable")?;
            store
                .save_recovery(&doc, &bytes, at, file_modified_at)
                .map_err(|e| format!("A recovery copy could not be kept: {e}"))
        }
        Job::Delete(doc) => {
            let mut store = store.lock().map_err(|_| "the store is unusable")?;
            store
                .delete_recovery(&doc)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        Job::Version { path, bytes, at } => {
            let mut store = store.lock().map_err(|_| "the store is unusable")?;
            store
                .keep_version(&path, &bytes, at)
                .map_err(|e| format!("The earlier version could not be kept: {e}"))
        }
        Job::Flush(done) => {
            let _ = done.send(());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ed_grid::Book;
    use ed_model::sheet::{CellRef, CellValue};

    use super::*;
    use crate::files::sheet_file::{SheetFile, read_xlsx};
    use crate::files::testdir::TestDir;

    #[test]
    fn copies_wait_for_a_pause_but_not_longer_than_a_minute() {
        let mut t = Timer::default();
        assert!(!t.due(0, 0));
        t.changed(1_000);
        assert!(!t.due(3_999, 0));
        assert!(t.due(4_000, 0));
        // Typing without a pause: due a minute after the first change.
        let mut t = Timer::default();
        for now in (0..=60_000).step_by(1_000) {
            assert!(!t.due(now, 0) || now >= MAX_MS, "{now}");
            t.changed(now);
        }
        assert!(t.due(60_000, 0));
        t.reset();
        assert!(!t.due(120_000, 0));
    }

    fn wait_for(store: &Arc<Mutex<Store>>, f: impl Fn(&Store) -> bool) {
        for _ in 0..500 {
            if f(&store.lock().unwrap()) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("the autosave thread did not get there");
    }

    #[test]
    fn a_copy_is_written_in_the_background_and_removed_in_order() {
        let dir = TestDir::new("autosave");
        let store = Arc::new(Mutex::new(Store::open(dir.path().join("t.db")).unwrap()));
        let session = Session::start(Some(&dir.path().join("sessions")), 1);
        let saver = Autosaver::start(store.clone());
        let mut book = Book::new();
        let mut link = SheetFile::new(&book);
        book.enter(0, CellRef { row: 0, col: 0 }, "नमस्ते").unwrap();
        let doc = session.doc_id(None);
        saver.send(Job::Save {
            doc: doc.clone(),
            snapshot: link.snapshot(&book).unwrap().into(),
            file_modified_at: None,
            at: 5,
        });
        wait_for(&store, |s| s.load_recovery(&doc).unwrap().is_some());
        let copy = store.lock().unwrap().load_recovery(&doc).unwrap().unwrap();
        let (back, _) = read_xlsx(&copy.bytes).unwrap();
        assert_eq!(
            back.cell(0, CellRef { row: 0, col: 0 }).unwrap().value,
            CellValue::Text("नमस्ते".into())
        );
        // A save and a delete sent together end with no copy.
        saver.send(Job::Save {
            doc: doc.clone(),
            snapshot: link.snapshot(&book).unwrap().into(),
            file_modified_at: None,
            at: 6,
        });
        saver.send(Job::Delete(doc.clone()));
        saver.flush();
        assert!(store.lock().unwrap().list_recoveries().unwrap().is_empty());
    }

    #[test]
    fn only_copies_of_ended_sessions_are_offered() {
        let dir = TestDir::new("sessions");
        let sessions = dir.path().join("sessions");
        let mut store = Store::open(dir.path().join("t.db")).unwrap();
        let crashed = Session::start(Some(&sessions), 1);
        let running = Session::start(Some(&sessions), 2);
        let me = Session::start(Some(&sessions), 3);
        let file = PathBuf::from(r"C:\कागज\Budget.xlsx");
        store
            .save_recovery(&crashed.doc_id(Some(&file)), b"a", 10, Some(7))
            .unwrap();
        store
            .save_recovery(&running.doc_id(None), b"b", 11, None)
            .unwrap();
        store
            .save_recovery(&me.doc_id(None), b"c", 12, None)
            .unwrap();
        // The crashed session's process is gone: its lock is free.
        drop(crashed);
        let left = left_behind(&store, &me);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].path.as_deref(), Some(file.as_path()));
        assert_eq!(left[0].file_modified_at, Some(7));
        drop(running);
        assert_eq!(left_behind(&store, &me).len(), 2);
    }

    #[test]
    fn a_session_that_ends_normally_leaves_no_lock_file() {
        let dir = TestDir::new("end");
        let sessions = dir.path().join("sessions");
        let mut s = Session::start(Some(&sessions), 5);
        assert_eq!(std::fs::read_dir(&sessions).unwrap().count(), 1);
        s.end();
        assert_eq!(std::fs::read_dir(&sessions).unwrap().count(), 0);
    }

    #[test]
    fn labels_read_back() {
        let s = Session::start(None, 9);
        assert_eq!(parse(&s.doc_id(None)), (s.id.clone(), None, Kind::Excel));
        let p = PathBuf::from(r"C:\a|b\c.xlsx");
        assert_eq!(
            parse(&s.doc_id(Some(&p))),
            (s.id.clone(), Some(p), Kind::Excel)
        );
        assert_eq!(
            parse(&DocId::unsaved("junk")),
            (String::new(), None, Kind::Excel)
        );
        // Word documents are told apart, saved or not.
        assert_eq!(
            parse(&s.word_doc_id(None)),
            (s.id.clone(), None, Kind::Word)
        );
        let d = PathBuf::from(r"C:\कागज\Report.docx");
        assert_eq!(
            parse(&s.word_doc_id(Some(&d))),
            (s.id.clone(), Some(d), Kind::Word)
        );
        assert_ne!(s.doc_id(None), s.word_doc_id(None));
        // And presentations.
        let pp = PathBuf::from(r"C:\स्लाइड\Talk.pptx");
        assert_eq!(
            parse(&s.slides_doc_id(Some(&pp))),
            (s.id.clone(), Some(pp), Kind::Presentation)
        );
        assert_eq!(
            parse(&s.id_for(Kind::Presentation, None)),
            (s.id.clone(), None, Kind::Presentation)
        );
    }
}
