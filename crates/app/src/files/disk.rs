//! Reading files and replacing them safely.
//!
//! A save never writes into the file it replaces. The new bytes go to a
//! temporary file in the same folder, are flushed to the disk, and only then
//! take the original's place in one rename. A crash, a full disk or a file
//! held open by another program leaves the original as it was.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Files larger than this are refused before reading: an .xlsx this big is
/// almost certainly not one we can hold in memory twice.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// What a file looked like on disk, to notice that someone else changed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Last modification, in Unix milliseconds.
    pub modified_ms: Option<i64>,
    /// Size in bytes; `None` when only the time is known, as for a
    /// recovered copy.
    pub len: Option<u64>,
}

impl Stamp {
    /// Whether the file now on disk is still the one this stamp describes.
    pub fn matches(&self, now: &Stamp) -> bool {
        self.modified_ms == now.modified_ms
            && match (self.len, now.len) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }
}

/// The stamp of the file at `path`, or `None` if there is no file.
pub fn stamp(path: &Path) -> io::Result<Option<Stamp>> {
    match fs::metadata(path) {
        Ok(m) => Ok(Some(Stamp {
            modified_ms: m.modified().ok().map(unix_ms),
            len: Some(m.len()),
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn unix_ms(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// The kinds of file the Open command may be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Xlsx,
    Docx,
    Pptx,
    Pdf,
    /// Known, but not supported yet; the text says what it is.
    NotYet(&'static str),
    Unknown,
}

pub fn kind_of(path: &Path) -> FileKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "xlsx" => FileKind::Xlsx,
        "docx" => FileKind::Docx,
        "doc" => FileKind::NotYet("Word 97-2003 documents (.doc)"),
        "docm" => FileKind::NotYet("Word documents with macros (.docm)"),
        "dotx" | "dotm" => FileKind::NotYet("Word templates"),
        "rtf" => FileKind::NotYet("RTF documents"),
        "odt" => FileKind::NotYet("OpenDocument text documents"),
        "xlsm" => FileKind::NotYet("Excel workbooks with macros (.xlsm)"),
        "xls" => FileKind::NotYet("Excel 97-2003 workbooks (.xls)"),
        "xlsb" => FileKind::NotYet("Excel binary workbooks (.xlsb)"),
        "xltx" | "xltm" => FileKind::NotYet("Excel templates"),
        "csv" | "tsv" => FileKind::NotYet("CSV files"),
        "ods" => FileKind::NotYet("OpenDocument spreadsheets"),
        "pdf" => FileKind::Pdf,
        "pptx" => FileKind::Pptx,
        "ppt" => FileKind::NotYet("PowerPoint 97-2003 presentations (.ppt)"),
        "pptm" => FileKind::NotYet("PowerPoint presentations with macros (.pptm)"),
        "potx" | "potm" => FileKind::NotYet("PowerPoint templates"),
        "ppsx" => FileKind::NotYet("PowerPoint shows (.ppsx)"),
        "odp" => FileKind::NotYet("OpenDocument presentations"),
        _ => FileKind::Unknown,
    }
}

/// Why a file could not be read.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    NotFound,
    Denied,
    /// Held by another program that does not let others read it.
    InUse,
    TooBig(u64),
    NotAFile,
    Other(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::NotFound => f.write_str("The file is not there any more."),
            ReadError::Denied => f.write_str("You do not have permission to read the file."),
            ReadError::InUse => {
                f.write_str("Another program has the file open and does not let others read it.")
            }
            ReadError::TooBig(n) => write!(
                f,
                "The file is too large to open ({} MB).",
                n / (1024 * 1024)
            ),
            ReadError::NotAFile => f.write_str("That is a folder, not a file."),
            ReadError::Other(e) => write!(f, "The file could not be read: {e}"),
        }
    }
}

pub fn read(path: &Path) -> Result<Vec<u8>, ReadError> {
    let meta = fs::metadata(path).map_err(read_error)?;
    if meta.is_dir() {
        return Err(ReadError::NotAFile);
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(ReadError::TooBig(meta.len()));
    }
    fs::read(path).map_err(read_error)
}

fn read_error(e: io::Error) -> ReadError {
    match e.kind() {
        io::ErrorKind::NotFound => ReadError::NotFound,
        io::ErrorKind::PermissionDenied => ReadError::Denied,
        _ if is_sharing_violation(&e) => ReadError::InUse,
        _ => ReadError::Other(e.to_string()),
    }
}

/// Windows' ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
fn is_sharing_violation(e: &io::Error) -> bool {
    // The numbers mean other things elsewhere.
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// Why a save did not happen. In every case the file on disk is unchanged.
#[derive(Debug, PartialEq, Eq)]
pub enum WriteError {
    /// The file is marked read-only.
    ReadOnly,
    /// Another program, usually Excel, has the file open.
    InUse,
    /// Windows refused; a protected folder or missing permission.
    Denied,
    /// The disk is full.
    Full,
    FolderMissing,
    Other(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::ReadOnly => f.write_str("The file is read-only."),
            WriteError::InUse => f.write_str(
                "The file is open in another program, such as Excel. Close it there and save again.",
            ),
            WriteError::Denied => {
                let system = if cfg!(windows) { "Windows" } else { "The system" };
                write!(
                    f,
                    "{system} does not allow saving here. The folder may be protected."
                )
            }
            WriteError::Full => f.write_str("The disk is full."),
            WriteError::FolderMissing => f.write_str("The folder is not there any more."),
            WriteError::Other(e) => write!(f, "The file could not be written: {e}"),
        }
    }
}

/// The steps of a save, so tests can make any of them fail.
pub trait Io {
    /// Creates a new file at `path`, writes `bytes` and flushes them to the
    /// disk. Fails if `path` exists.
    fn write_new(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Puts `from` in the place of `to` in one step, replacing it.
    fn replace(&mut self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove(&mut self, path: &Path) -> io::Result<()>;
}

/// The real file system.
pub struct RealIo;

impl Io for RealIo {
    fn write_new(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn replace(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        // On Windows this is MoveFileEx with MOVEFILE_REPLACE_EXISTING.
        fs::rename(from, to)
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder and
/// returns the new file's stamp. On any error the old file, if there was
/// one, is untouched and the temporary file is gone.
pub fn replace_safely(path: &Path, bytes: &[u8], io: &mut dyn Io) -> Result<Stamp, WriteError> {
    // A link stays a link: the file it leads to is the one replaced.
    #[cfg(unix)]
    let followed = fs::canonicalize(path);
    #[cfg(unix)]
    let path = followed.as_deref().unwrap_or(path);
    let meta = match fs::metadata(path) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(write_error(e, path)),
    };
    if meta.as_ref().is_some_and(|m| m.is_dir()) {
        return Err(WriteError::Other("there is a folder with that name".into()));
    }
    if meta.as_ref().is_some_and(|m| m.permissions().readonly()) {
        return Err(WriteError::ReadOnly);
    }
    let temp = temp_path(path);
    if let Err(e) = io.write_new(&temp, bytes) {
        let _ = io.remove(&temp);
        return Err(write_error(e, path));
    }
    // Who may read the file stays as it was.
    #[cfg(unix)]
    if let Some(m) = &meta {
        let _ = fs::set_permissions(&temp, m.permissions());
    }
    if let Err(e) = io.replace(&temp, path) {
        let _ = io.remove(&temp);
        return Err(write_error(e, path));
    }
    match stamp(path) {
        Ok(Some(s)) => Ok(s),
        Ok(None) => Err(WriteError::Other("the saved file disappeared".into())),
        Err(e) => Err(write_error(e, path)),
    }
}

/// `.Budget.xlsx.1734300000123-4.saving` next to `Budget.xlsx`.
pub fn temp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = unix_ms(SystemTime::now());
    path.with_file_name(format!(".{name}.{stamp}-{}-{n}.saving", std::process::id()))
}

fn write_error(e: io::Error, path: &Path) -> WriteError {
    // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL
    let full = cfg!(windows) && matches!(e.raw_os_error(), Some(112 | 39));
    if full || e.kind() == io::ErrorKind::StorageFull {
        return WriteError::Full;
    }
    if is_sharing_violation(&e) {
        return WriteError::InUse;
    }
    match e.kind() {
        io::ErrorKind::PermissionDenied if office_locks(path).iter().any(|l| l.exists()) => {
            WriteError::InUse
        }
        io::ErrorKind::PermissionDenied => WriteError::Denied,
        io::ErrorKind::NotFound => WriteError::FolderMissing,
        _ => WriteError::Other(e.to_string()),
    }
}

/// The owner file Excel keeps next to a workbook it has open: `~$Budget.xlsx`.
pub fn excel_lock(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("~${name}"))
}

/// The owner files Excel and Word keep next to a file they have open:
/// `~$Budget.xlsx`, and for Word, with long names, `~$port.docx` for
/// `Report.docx`.
pub fn office_locks(path: &Path) -> Vec<PathBuf> {
    let mut v = vec![excel_lock(path)];
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = path
        .file_stem()
        .map(|n| n.to_string_lossy().chars().count())
        .unwrap_or_default();
    if stem > 6 {
        let short: String = name.chars().skip(2).collect();
        v.push(path.with_file_name(format!("~${short}")));
    }
    v
}

/// `path` with `.ext` added unless it already ends so, in any case.
pub fn with_ext(path: PathBuf, ext: &str) -> PathBuf {
    let has = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext));
    if has {
        path
    } else {
        let mut s = path.into_os_string();
        s.push(".");
        s.push(ext);
        PathBuf::from(s)
    }
}

/// Opens or creates a lock that lasts while the returned file is open.
pub fn try_lock(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::testdir::TestDir;

    /// The real file system, failing at a chosen step. A failed write
    /// leaves half the bytes behind, as a full disk does.
    struct Failing {
        write: bool,
        replace: bool,
    }

    impl Io for Failing {
        fn write_new(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            if self.write {
                let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
                f.write_all(&bytes[..bytes.len() / 2])?;
                return Err(io::Error::from_raw_os_error(112));
            }
            RealIo.write_new(path, bytes)
        }
        fn replace(&mut self, from: &Path, to: &Path) -> io::Result<()> {
            if self.replace {
                return Err(io::Error::from_raw_os_error(32));
            }
            RealIo.replace(from, to)
        }
        fn remove(&mut self, path: &Path) -> io::Result<()> {
            RealIo.remove(path)
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn a_save_replaces_the_file_and_leaves_nothing_else() {
        let dir = TestDir::new("replace");
        let path = dir.path().join("बजेट.xlsx");
        fs::write(&path, b"old").unwrap();
        let s = replace_safely(&path, b"new content", &mut RealIo).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new content");
        assert_eq!(s.len, Some(11));
        assert_eq!(names(dir.path()), ["बजेट.xlsx"]);
        // A new file is created the same way.
        let fresh = dir.path().join("new.xlsx");
        replace_safely(&fresh, b"x", &mut RealIo).unwrap();
        assert_eq!(fs::read(&fresh).unwrap(), b"x");
    }

    #[test]
    fn a_full_disk_or_a_failed_rename_keeps_the_original() {
        let dir = TestDir::new("failing");
        let path = dir.path().join("Book.xlsx");
        fs::write(&path, b"original").unwrap();
        let full = replace_safely(
            &path,
            b"0123456789",
            &mut Failing {
                write: true,
                replace: false,
            },
        );
        assert_eq!(full, Err(WriteError::Full));
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(names(dir.path()), ["Book.xlsx"]);

        let busy = replace_safely(
            &path,
            b"0123456789",
            &mut Failing {
                write: false,
                replace: true,
            },
        );
        assert_eq!(busy, Err(WriteError::InUse));
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(names(dir.path()), ["Book.xlsx"]);
    }

    #[test]
    fn a_read_only_file_is_refused_untouched() {
        let dir = TestDir::new("readonly");
        let path = dir.path().join("Locked.xlsx");
        fs::write(&path, b"original").unwrap();
        let mut p = fs::metadata(&path).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&path, p).unwrap();
        assert_eq!(
            replace_safely(&path, b"new", &mut RealIo),
            Err(WriteError::ReadOnly)
        );
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(names(dir.path()), ["Locked.xlsx"]);
        let mut p = fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        fs::set_permissions(&path, p).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_links_and_who_may_read() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = TestDir::new("link");
        let (file, link) = (dir.path().join("a.xlsx"), dir.path().join("b.xlsx"));
        fs::write(&file, b"one").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&file, &link).unwrap();
        replace_safely(&link, b"two", &mut RealIo).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_open_without_sharing_is_reported_in_use() {
        let dir = TestDir::new("inuse");
        let path = dir.path().join("Open.xlsx");
        fs::write(&path, b"original").unwrap();
        // Excel opens workbooks so that nobody else may write, rename or
        // delete them.
        use std::os::windows::fs::OpenOptionsExt;
        let held = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let r = replace_safely(&path, b"new", &mut RealIo);
        assert!(
            matches!(r, Err(WriteError::InUse | WriteError::Denied)),
            "{r:?}"
        );
        drop(held);
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(names(dir.path()), ["Open.xlsx"]);
    }

    #[test]
    fn stamps_notice_changes() {
        let dir = TestDir::new("stamp");
        let path = dir.path().join("a.xlsx");
        assert_eq!(stamp(&path).unwrap(), None);
        fs::write(&path, b"one").unwrap();
        let first = stamp(&path).unwrap().unwrap();
        fs::write(&path, b"three").unwrap();
        let second = stamp(&path).unwrap().unwrap();
        assert!(!first.matches(&second));
        let time_only = Stamp {
            modified_ms: second.modified_ms,
            len: None,
        };
        assert!(time_only.matches(&second));
    }

    #[test]
    fn file_kinds_and_names() {
        assert_eq!(kind_of(Path::new("a.XLSX")), FileKind::Xlsx);
        assert_eq!(kind_of(Path::new("r.DocX")), FileKind::Docx);
        assert_eq!(kind_of(Path::new("talk.PPTX")), FileKind::Pptx);
        assert!(matches!(kind_of(Path::new("old.ppt")), FileKind::NotYet(_)));
        assert!(matches!(kind_of(Path::new("r.doc")), FileKind::NotYet(_)));
        assert!(matches!(kind_of(Path::new("x.xls")), FileKind::NotYet(_)));
        assert!(matches!(kind_of(Path::new("x.xlsm")), FileKind::NotYet(_)));
        assert_eq!(kind_of(Path::new("x.PDF")), FileKind::Pdf);
        assert_eq!(kind_of(Path::new("notes")), FileKind::Unknown);
        assert_eq!(
            with_ext(PathBuf::from(r"C:\a\Budget"), "xlsx"),
            PathBuf::from(r"C:\a\Budget.xlsx")
        );
        assert_eq!(
            with_ext(PathBuf::from(r"C:\a\B.XLSX"), "xlsx"),
            PathBuf::from(r"C:\a\B.XLSX")
        );
        assert_eq!(
            with_ext(PathBuf::from("खाता.v2"), "docx"),
            PathBuf::from("खाता.v2.docx")
        );
        assert_eq!(
            excel_lock(Path::new(r"C:\a\B.xlsx")),
            PathBuf::from(r"C:\a\~$B.xlsx")
        );
        assert_eq!(
            office_locks(Path::new(r"C:\a\Quarterly.docx")),
            [
                PathBuf::from(r"C:\a\~$Quarterly.docx"),
                PathBuf::from(r"C:\a\~$arterly.docx")
            ]
        );
    }

    #[test]
    fn reading_reports_what_went_wrong() {
        let dir = TestDir::new("read");
        assert_eq!(
            read(&dir.path().join("none.xlsx")),
            Err(ReadError::NotFound)
        );
        assert_eq!(read(dir.path()), Err(ReadError::NotAFile));
    }
}
