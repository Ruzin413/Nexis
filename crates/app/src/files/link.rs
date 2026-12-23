//! What every open file shares: where it lives, what it was on disk when
//! read or saved, and writing it safely.

use std::path::{Path, PathBuf};

use super::disk::{self, Io, Stamp, WriteError};

/// Why a save did not happen. The file on disk is unchanged.
#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The document could not be turned into a file.
    Encode(String),
    /// The file on disk changed since it was opened or last saved.
    Changed,
    Write(WriteError),
    /// The file was written, but reading it back failed: it may be
    /// damaged. The document stays marked as changed.
    Verify(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Encode(e) => write!(f, "The file could not be made: {e}"),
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

/// A document's file: none for one never saved.
#[derive(Clone, Debug, Default)]
pub struct Link {
    path: Option<PathBuf>,
    /// The file as it was when read or saved.
    stamp: Option<Stamp>,
}

impl Link {
    /// A file read from `path`, whose bytes were `stamp` on disk.
    pub fn opened(path: PathBuf, stamp: Option<Stamp>) -> Link {
        Link {
            path: Some(path),
            stamp,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn stamp(&self) -> Option<Stamp> {
        self.stamp
    }

    /// The file name, or `untitled` for a document never saved.
    pub fn name(&self, untitled: &str) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| untitled.to_owned(), |n| n.to_string_lossy().into_owned())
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

    /// Writes `bytes` to `path` and makes it this link's file. Asks first,
    /// by [`SaveError::Changed`], when the file is this link's and changed
    /// on disk, unless told to overwrite. On error nothing changed.
    pub fn write(
        &mut self,
        bytes: &[u8],
        path: &Path,
        check: Check,
        io: &mut dyn Io,
    ) -> Result<(), SaveError> {
        let same_file = self.path.as_deref() == Some(path);
        if check == Check::IfUnchanged && same_file && !self.unchanged_on_disk() {
            return Err(SaveError::Changed);
        }
        let bytes = super::form::for_path(bytes.to_vec(), path).map_err(SaveError::Encode)?;
        let stamp = disk::replace_safely(path, &bytes, io).map_err(SaveError::Write)?;
        self.path = Some(path.to_path_buf());
        self.stamp = Some(stamp);
        Ok(())
    }
}
